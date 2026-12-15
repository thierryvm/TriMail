//! The analysis: reads the whole cached mailbox and proposes a tidy-up plan.
//!
//! This is the "expert who does the work": it groups the mail by sender
//! organisation (every address of `mediamarkt.be` together), sorts each
//! group into a category, and proposes the folder that receives it,
//! reusing Thierry's own folders whenever one fits. Nothing here touches
//! the mailbox: the plan is only a proposal that Thierry reviews, corrects
//! and applies (ADR 0012, ADR 0013).
//!
//! Safety rules, hard-coded on purpose:
//! - people Thierry writes to stay where they are, and so does his own mail,
//!   except school mail and relatives, and only into a folder he made for
//!   them ("Scolarité & école", "Famille");
//! - flagged mail never moves;
//! - only the inbox and the archive are tidied: mail he already filed stays;
//! - the plan never deletes: the "À jeter" step only *offers* old promotions
//!   (or senders he marked "À jeter", or old bounce notices) for the quarantine.
//!
//! Thierry's corrections become [`Rule`]s, which win over every guess.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::cache::MessageMeta;
use crate::folders::MailFolder;

/// A category the analysis can recognise, with the folder it proposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// People Thierry writes to: kept where they are.
    People,
    /// Banks and payments.
    Bank,
    /// Insurance.
    Insurance,
    /// Health insurance funds, doctors, hospitals.
    Health,
    /// Bills, subscriptions, utilities.
    Bills,
    /// Public services and taxes.
    Admin,
    /// Orders and deliveries.
    Orders,
    /// Trips and bookings.
    Travel,
    /// Social networks.
    Social,
    /// Games, game stores and launchers.
    Games,
    /// Account notifications, security codes, services.
    Notifications,
    /// Newsletters and promotions.
    Newsletters,
    /// Nothing recognised: left where it is.
    Unsorted,
}

impl Category {
    /// Every category, in display order.
    pub const ALL: [Self; 13] = [
        Self::People,
        Self::Bank,
        Self::Insurance,
        Self::Health,
        Self::Bills,
        Self::Admin,
        Self::Orders,
        Self::Travel,
        Self::Social,
        Self::Games,
        Self::Notifications,
        Self::Newsletters,
        Self::Unsorted,
    ];

    /// Name of the folder proposed when Thierry has none for it, or
    /// `None` when the mail stays put.
    #[must_use]
    pub fn folder_name(self) -> Option<&'static str> {
        match self {
            Self::People | Self::Unsorted => None,
            Self::Bank => Some("Banque"),
            Self::Insurance => Some("Assurances"),
            Self::Health => Some("Santé & mutuelle"),
            Self::Bills => Some("Factures"),
            Self::Admin => Some("Administration"),
            Self::Orders => Some("Achats & livraisons"),
            Self::Travel => Some("Voyages"),
            Self::Social => Some("Réseaux sociaux"),
            Self::Games => Some("Jeux & loisirs"),
            Self::Notifications => Some("Notifications"),
            Self::Newsletters => Some("Newsletters & promos"),
        }
    }

    /// Label shown to Thierry.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::People => "Personnes",
            Self::Unsorted => "Non classé",
            other => other.folder_name().unwrap_or("?"),
        }
    }

    /// Words that, found in one of Thierry's folder names, mean that
    /// folder plays this role. Matched on whole words, accents removed.
    fn folder_hints(self) -> &'static [&'static str] {
        match self {
            Self::People | Self::Unsorted => &[],
            Self::Bank => &["banque", "banques", "bank", "finances", "compte", "comptes"],
            Self::Insurance => &["assurance", "assurances", "insurance"],
            Self::Health => &["sante", "mutuelle", "mutualite", "medical", "medecin"],
            Self::Bills => &[
                "facture",
                "factures",
                "invoice",
                "invoices",
                "energie",
                "fournisseurs",
                "logement",
            ],
            Self::Admin => &[
                "administration",
                "administratif",
                "admin",
                "impots",
                "impot",
                "etat",
                "fiscal",
                "fiscale",
                "fiscales",
            ],
            Self::Orders => &[
                "achat",
                "achats",
                "commande",
                "commandes",
                "livraison",
                "livraisons",
                "shopping",
            ],
            Self::Travel => &["voyage", "voyages", "travel", "vacances"],
            Self::Social => &["reseaux", "social", "sociaux"],
            Self::Games => &["jeux", "jeu", "loisirs", "gaming", "games"],
            Self::Notifications => &["notification", "notifications"],
            Self::Newsletters => &[
                "newsletter",
                "newsletters",
                "promo",
                "promos",
                "publicite",
                "pub",
            ],
        }
    }

    /// Sender domains of this category. An entry with a dot is a domain,
    /// matched exactly or as a parent (`ing.be` matches `mail.ing.be`, not
    /// `fastspring.com`). An entry without a dot is a brand, matched as a
    /// whole label of the domain (`amazon` matches `amazon.com.be`).
    fn domains(self) -> &'static [&'static str] {
        match self {
            Self::Bank => &[
                "bnpparibasfortis",
                "fortis.be",
                "belfius",
                "ing.be",
                "ing.com",
                "kbc",
                "cbc.be",
                "argenta",
                "crelan",
                "keytrade",
                "keytradebank",
                "beobank",
                "fintro",
                "hellobank",
                "paypal",
                "revolut",
                "wise.com",
                "n26.com",
                "bancontact",
                "payconiq",
                "visa",
                "mastercard",
                "americanexpress",
                "bpostbank",
                "vdk.be",
                "europabank",
            ],
            Self::Insurance => &[
                "axa",
                "ethias",
                "ag.be",
                "aginsurance",
                "allianz",
                "baloise",
                "dkv.be",
                "pv.be",
                "vivium",
                "federale.be",
                "touring.be",
                "europ-assistance",
                "corona-direct",
                "yuzzu",
            ],
            Self::Health => &[
                "solidaris",
                "partenamut",
                "mc.be",
                "helan",
                "mutualite",
                "mutualites-libres",
                "mloz.be",
                "lamutuellelibre",
                "mutsoc.be",
                "doctoranytime",
                "doctena",
                "mynexuzhealth",
                "chu",
                "chr",
                "chuliege",
                "inami.fgov.be",
                "basic-fit",
                "jimsfitness",
            ],
            Self::Bills => &[
                "proximus",
                "orange.be",
                "telenet",
                "voo",
                "engie",
                "luminus",
                "totalenergies",
                "mega.be",
                "eneco",
                "scarlet",
                "base.be",
                "edpnet",
                "swde",
                "cile.be",
                "ores.be",
                "resa.be",
                "fluvius",
                "netflix",
                "spotify",
                "disneyplus",
                "deezer",
                "mobilevikings",
                "digi.be",
            ],
            Self::Admin => &[
                "belgium.be",
                "fgov.be",
                "minfin",
                "myminfin",
                "ebox",
                "itsme",
                "onem.be",
                "wallonie.be",
                "socialsecurity.be",
                "mypension.be",
                "service-public.fr",
                "gouv.fr",
                "irisbox",
                "mycareer.be",
            ],
            Self::Orders => &[
                "amazon",
                "bol.com",
                "zalando",
                "coolblue",
                "aliexpress",
                "ebay",
                "vinted",
                "fnac",
                "mediamarkt",
                "vandenborre",
                "krefel",
                "ikea",
                "decathlon",
                "action.com",
                "temu",
                "shein",
                "dhl",
                "ups.com",
                "postnl",
                "gls",
                "dpd",
                "bpost",
                "mailbpost",
                "colissimo",
                "mondialrelay",
                "cdiscount",
                "lidl",
                "aldi",
                "colruyt",
                "brico",
                "hubo",
                "gamma.be",
                "emma-matelas",
                "sosav",
                "paddle.com",
                "fastspring.com",
                "leboncoin",
                "2ememain",
                "torfs",
                "jbc",
            ],
            Self::Travel => &[
                "booking.com",
                "airbnb",
                "expedia",
                "ryanair",
                "brusselsairlines",
                "tuifly",
                "tui",
                "easyjet",
                "transavia",
                "sncb",
                "belgiantrain",
                "eurostar",
                "flixbus",
                "trivago",
                "hotels.com",
                "accor",
                "europcar",
                "sixt",
                "charleroi-airport",
                "brusselsairport",
            ],
            Self::Social => &[
                "facebook",
                "facebookmail",
                "instagram",
                "linkedin",
                "twitter",
                "x.com",
                "tiktok",
                "pinterest",
                "snapchat",
                "reddit",
                "redditmail",
                "discord",
                "youtube",
                "whatsapp",
                "messenger",
                "tumblr",
                "bsky",
                "threads.net",
                "quora",
            ],
            Self::Notifications => &[
                "github.com",
                "gitlab.com",
                "google.com",
                "microsoft.com",
                "live.com",
                "apple.com",
                "dropbox",
                "vercel",
                "supabase",
                "anthropic",
                "openai",
                "notion",
                "slack",
                "zoom.us",
                "adobe",
                "myedenred",
                "edenred",
                "sodexo",
                "pluxee",
            ],
            Self::Games => &[
                "steampowered",
                "steamcommunity",
                "epicgames",
                "playstation",
                "sonyentertainmentnetwork",
                "sony.com",
                "xbox",
                "nintendo",
                "ubisoft",
                "riotgames",
                "blizzard",
                "battle.net",
                "ea.com",
                "gog.com",
                "gamigo",
                "trionworlds",
                "wargaming",
                "robertsspaceindustries",
                "square-enix",
                "roblox",
                "instant-gaming",
                "xsolla",
                "coregames",
                "dualthegame",
            ],
            Self::People | Self::Newsletters | Self::Unsorted => &[],
        }
    }

    /// Words of a subject line that mean this category (accents removed).
    fn subject_words(self) -> &'static [&'static str] {
        match self {
            Self::Bank => &[
                "extrait de compte",
                "virement",
                "domiciliation",
                "releve de compte",
            ],
            Self::Insurance => &["sinistre", "police d'assurance", "avis d'echeance"],
            Self::Health => &["remboursement de soins", "mutuelle", "rendez-vous medical"],
            Self::Bills => &[
                "facture",
                "invoice",
                "votre abonnement",
                "recu de paiement",
                "receipt",
            ],
            Self::Admin => &[
                "avertissement-extrait de role",
                "declaration",
                "impot",
                "my ebox",
            ],
            Self::Orders => &[
                "votre commande",
                "your order",
                "commande n",
                "livraison",
                "expedie",
                "shipped",
                "colis",
                "suivi de",
                "order confirmation",
            ],
            Self::Travel => &[
                "reservation",
                "booking confirmation",
                "carte d'embarquement",
                "e-ticket",
            ],
            Self::Notifications => &[
                "code de verification",
                "verification code",
                "connexion",
                "sign-in",
                "securite",
                "security alert",
                "mot de passe",
                "password",
            ],
            Self::Newsletters => &[
                "newsletter",
                "promo",
                "soldes",
                "% de reduction",
                "offre",
                "black friday",
                "unsubscribe",
                "desabonner",
            ],
            Self::People | Self::Social | Self::Games | Self::Unsorted => &[],
        }
    }
}

/// Where a rule sends a sender's mail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Target {
    /// Do not touch: the mail stays where it is.
    Keep,
    /// File it where the category goes.
    Category(Category),
    /// File it in this folder (one of Thierry's, or a new one).
    Folder(String),
    /// Offer it in the "À jeter" step (Deleted Items, never for good).
    Trash,
}

/// One of Thierry's corrections, remembered for every later analysis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    /// A full address (`news@shop.be`) or a whole domain (`@shop.be`).
    pub sender: String,
    /// Where the mail goes.
    pub target: Target,
}

impl Rule {
    /// Whether this rule covers `address` (case-insensitive). A domain rule
    /// covers its sub-domains too.
    #[must_use]
    pub fn matches(&self, address: &str) -> bool {
        let address = address.to_lowercase();
        let pattern = self.sender.trim().to_lowercase();
        if let Some(domain) = pattern.strip_prefix('@') {
            !domain.is_empty() && domain_matches(domain_of(&address), domain)
        } else {
            !pattern.is_empty() && address == pattern
        }
    }
}

/// Where the plan sends a group of mail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Destination {
    /// A folder that already exists.
    Existing {
        /// Graph folder id.
        id: String,
        /// Its name.
        name: String,
    },
    /// A folder the plan creates first.
    New {
        /// Its name.
        name: String,
    },
}

impl Destination {
    /// Folder name, for display.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Existing { name, .. } | Self::New { name } => name,
        }
    }
}

/// All the mail of one sender organisation, as the plan sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SenderGroup {
    /// Group key: `@domain.be` for an organisation, or a full address for
    /// a person on a public mail service (gmail, hotmail...).
    pub address: String,
    /// Display name, when known.
    pub name: Option<String>,
    /// The addresses of the group, most frequent first.
    pub addresses: Vec<String>,
    /// Category chosen.
    pub category: Category,
    /// Why, in French, shown to Thierry.
    pub reason: String,
    /// The category comes from one of Thierry's rules.
    pub from_rule: bool,
    /// Messages in the group, every folder included.
    pub total: usize,
    /// Unread messages.
    pub unread: usize,
    /// Most recent `receivedDateTime`.
    pub last_received: Option<String>,
    /// Where its movable mail goes, `None` when it stays put.
    pub destination: Option<Destination>,
    /// Why the mail that does not move stays, in French.
    pub stay_note: Option<String>,
    /// Messages the "À ranger" step moves.
    pub moves: Vec<PlannedMove>,
    /// Messages the "À jeter" step offers for Deleted Items.
    pub cleanup: Vec<PlannedMove>,
}

/// One message the plan moves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannedMove {
    /// Message id.
    pub id: String,
    /// Folder it is in now.
    pub from_folder: String,
}

/// The whole proposal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Plan {
    /// Messages read.
    pub analysed: usize,
    /// Folders to create before moving.
    pub new_folders: Vec<String>,
    /// Groups, biggest first.
    pub groups: Vec<SenderGroup>,
    /// Messages moved in total by the "À ranger" step.
    pub move_count: usize,
    /// Messages per category, every folder included.
    pub by_category: Vec<(Category, usize)>,
    /// Messages offered by the "À jeter" step, all groups together.
    pub cleanup_count: usize,
}

/// Mail received before this many days counts as old for the clean-up of
/// promotions.
pub const OLD_PROMO_DAYS: i64 = 365;

/// Categories whose old promotional mail is offered for the bin, one by one.
const STRAY_PROMO_CATEGORIES: [Category; 4] = [
    Category::Orders,
    Category::Notifications,
    Category::Games,
    Category::Unsorted,
];

/// Whether a subject is plainly an advert. Stricter than the Newsletters
/// words: "offre" alone also means a job or an energy offer.
fn is_promo_subject(subject: Option<&str>) -> bool {
    const WORDS: [&str; 10] = [
        "newsletter",
        "promo",
        "soldes",
        "black friday",
        "% de reduction",
        "remise",
        "vente flash",
        "derniers jours",
        "bon d'achat",
        "livraison offerte",
    ];
    let folded = fold(subject.unwrap_or_default());
    WORDS.iter().any(|w| folded.contains(w))
}

/// Folders whose mail the plan may move: the inbox and the archive. Mail
/// Thierry already filed elsewhere is his choice and stays.
const MOVABLE: [&str; 2] = ["inbox", "archive"];

/// Public mail services: an address there is a person, not an
/// organisation, so it is grouped on its own.
const PERSONAL_DOMAINS: [&str; 22] = [
    "gmail.com",
    "googlemail.com",
    "hotmail.com",
    "hotmail.be",
    "hotmail.fr",
    "outlook.com",
    "outlook.be",
    "outlook.fr",
    "live.com",
    "live.be",
    "live.fr",
    "msn.com",
    "yahoo.com",
    "yahoo.fr",
    "icloud.com",
    "me.com",
    "proton.me",
    "protonmail.com",
    "skynet.be",
    "telenet.be",
    "voo.be",
    "gmx.com",
];

/// Two-label public suffixes, so `amazon.com.be` is one organisation.
const SECOND_LEVEL: [&str; 8] = [
    "com.be", "co.uk", "org.uk", "com.au", "co.jp", "com.br", "co.nz", "ac.be",
];

fn domain_of(address: &str) -> &str {
    address.rsplit_once('@').map_or("", |(_, d)| d)
}

fn local_of(address: &str) -> &str {
    address.rsplit_once('@').map_or(address, |(l, _)| l)
}

/// `domain` is `parent` or one of its sub-domains.
fn domain_matches(domain: &str, parent: &str) -> bool {
    domain == parent
        || domain
            .strip_suffix(parent)
            .is_some_and(|head| head.ends_with('.'))
}

/// Whether a domain belongs to an entry of [`Category::domains`].
fn domain_hit(domain: &str, entry: &str) -> bool {
    if entry.contains('.') {
        domain_matches(domain, entry)
    } else {
        domain.split('.').any(|label| label == entry)
    }
}

/// The organisation behind a domain: `news-be.mediamarkt.be` and
/// `mediamarkt.be` are both `mediamarkt.be`.
#[must_use]
pub fn organisation(domain: &str) -> String {
    let labels: Vec<&str> = domain.split('.').filter(|l| !l.is_empty()).collect();
    let last_two = labels
        .len()
        .checked_sub(2)
        .and_then(|i| labels.get(i..))
        .map(|pair| pair.join("."));
    let keep = if last_two.is_some_and(|p| SECOND_LEVEL.contains(&p.as_str())) {
        3
    } else {
        2
    };
    labels
        .get(labels.len().saturating_sub(keep)..)
        .unwrap_or_default()
        .join(".")
}

fn is_personal_domain(domain: &str) -> bool {
    PERSONAL_DOMAINS.contains(&domain)
}

/// The group a sender belongs to: its organisation, or itself on a public
/// mail service.
#[must_use]
pub fn group_key(address: &str) -> String {
    let address = address.trim().to_lowercase();
    let domain = domain_of(&address);
    if domain.is_empty() || is_personal_domain(domain) {
        address
    } else {
        format!("@{}", organisation(domain))
    }
}

/// Lower-case, accents removed, for folder-name and subject matching.
fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

/// A folder name without its leading number (`09 Newsletters` →
/// `newsletters`), folded.
fn bare_name(name: &str) -> String {
    fold(name)
        .trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, ' ' | '.' | '-' | '_'))
        .trim()
        .to_owned()
}

fn words(name: &str) -> Vec<String> {
    bare_name(name)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Folders that hold mail "for later" rather than by subject: what is in
/// them says nothing about where a sender belongs.
fn is_catch_all(name: &str) -> bool {
    let bare = bare_name(name);
    bare.starts_with("a verifier")
        || bare.starts_with("trimail")
        || matches!(
            bare.as_str(),
            "archive"
                | "archives"
                | "junk"
                | "infected items"
                | "elements infectes"
                | "historique des conversations"
                | "conversation history"
                | "notes"
                | "abonnements rss"
                | "rss feeds"
                | "rss subscriptions"
                | "a trier"
                | "divers"
        )
}

/// Full path of every folder (`02 Assurances / Ethias`), and whether it
/// sits in a catch-all folder at any level.
#[must_use]
pub fn folder_paths(folders: &[MailFolder]) -> HashMap<String, (String, bool)> {
    let by_id: HashMap<&str, &MailFolder> = folders.iter().map(|f| (f.id.as_str(), f)).collect();
    folders
        .iter()
        .map(|f| {
            let mut parts = vec![f.name.as_str()];
            let mut catch_all = f.well_known.is_some() || is_catch_all(&f.name);
            let mut parent = f.parent_id.as_deref();
            while let Some(p) = parent.and_then(|id| by_id.get(id)) {
                if parts.len() >= 32 {
                    break;
                }
                parts.push(p.name.as_str());
                catch_all |= is_catch_all(&p.name);
                parent = p.parent_id.as_deref();
            }
            parts.reverse();
            (f.id.clone(), (parts.join(" / "), catch_all))
        })
        .collect()
}

/// The folder where Thierry already files most of a group's mail, when
/// he clearly does: at least two messages and more than half of what he
/// filed by hand. Catch-all folders do not count.
fn learned_folder<'a>(
    mail: &[&MessageMeta],
    paths: &'a HashMap<String, (String, bool)>,
) -> Option<(&'a str, &'a str, usize)> {
    let mut tally: HashMap<&str, usize> = HashMap::new();
    let mut filed = 0;
    for m in mail {
        if let Some((id, (_, false))) = paths.get_key_value(m.folder_id.as_str()) {
            *tally.entry(id.as_str()).or_default() += 1;
            filed += 1;
        }
    }
    let (id, n) = tally
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))?;
    (n >= 2 && n * 2 > filed).then(|| {
        let (key, (path, _)) = paths.get_key_value(id)?;
        Some((key.as_str(), path.as_str(), n))
    })?
}

/// Whether one of the addresses belongs to an organisation of
/// [`Category::domains`], the surest guess TriMail makes.
fn recognised(addresses: &[String]) -> bool {
    addresses.iter().any(|address| {
        let domain = domain_of(address);
        !(is_personal_domain(domain) && !looks_automatic(local_of(address)))
            && Category::ALL
                .iter()
                .any(|c| c.domains().iter().any(|d| domain_hit(domain, d)))
    })
}

/// Shortest organisation name matched against folder names: shorter ones
/// (`x`, `tui`, `ing`) are whole words of too many names.
const MIN_NAME_LEN: usize = 4;

/// One of Thierry's folders whose name holds the organisation of `key`
/// (`@zoomit.be` → `Zoomit – documents`) as a whole word, with its full
/// path. Catch-all folders do not count; the biggest folder wins a tie.
fn folder_named_after(
    key: &str,
    folders: &[MailFolder],
    paths: &HashMap<String, (String, bool)>,
) -> Option<(String, String)> {
    let org = key.strip_prefix('@')?;
    let name = fold(org.split('.').next()?);
    if name.chars().count() < MIN_NAME_LEN {
        return None;
    }
    folders
        .iter()
        .filter(|f| f.well_known.is_none())
        .filter(|f| words(&f.name).contains(&name))
        .filter_map(|f| {
            let (path, catch_all) = paths.get(&f.id)?;
            (!catch_all).then_some((f, path))
        })
        .max_by(|a, b| a.0.total.cmp(&b.0.total).then_with(|| b.1.cmp(a.1)))
        .map(|(f, path)| (f.id.clone(), path.clone()))
}

/// A subject that clearly belongs to one theme, and the words of the
/// folder that holds that theme (accents removed).
struct Topic {
    subject_words: &'static [&'static str],
    folder_words: &'static [&'static str],
    /// Whether mail from people Thierry writes to may follow the topic.
    people_too: bool,
    /// How many subjects must name the theme: common words ("histoire",
    /// "période", "tuto") in one lone subject do not make a theme.
    min_hits: usize,
}

/// School: teachers write to parents, and those mail belong with the
/// school, not loose in the inbox. Security: codes and sign-in alerts.
/// Training: online courses and tutorials. Meal vouchers: the card a
/// Belgian employer pays them on, whoever issues it.
const TOPICS: [Topic; 4] = [
    Topic {
        subject_words: &[
            "devoir",
            "bulletin",
            "cours ",
            "cours de",
            "math",
            "physique",
            "chimie",
            "anglais",
            "francais",
            "geographie",
            "histoire",
            "biologie",
            "cours bio",
            "exercice",
            "correctif",
            "confinement",
            "apprentissages",
            "reunion pedagogique",
            "choix de cours",
            "annee scolaire",
            "ecole",
            "eleve",
            "classe",
            "professeur",
            "athenee",
            "lecture",
            "rentree",
            "parents",
            "periode",
            "examen",
            "horaire",
            "enseignement",
            "remediation",
            "deliberation",
            "absence",
            "choix d'option",
            "philosophique",
            "pms",
        ],
        folder_words: &["scolarite", "ecole", "school", "scolaire"],
        people_too: true,
        min_hits: 2,
    },
    Topic {
        subject_words: &[
            "code de verification",
            "verification code",
            "mot de passe",
            "password",
            "alerte de securite",
            "security alert",
            "securite",
            "security",
            "connexion",
            "sign-in",
            "sign in",
            "new login",
            "connected to your",
            "connectee",
            "connectees",
            "authentification",
            "passkey",
            "ssh",
            "access token",
            "oauth",
            "added to your account",
            "verify your email",
            "verifiez votre adresse",
            "two-factor",
            "double authentification",
        ],
        folder_words: &["securite", "security"],
        people_too: false,
        min_hits: 1,
    },
    Topic {
        subject_words: &[
            " formation",
            "mooc",
            "tuto",
            "module gratuit",
            "chapitre gratuit",
            "cours en ligne",
            "e-learning",
            "webinaire",
            "webinar",
            "masterclass",
        ],
        folder_words: &["formation", "formations", "training", "apprentissage"],
        people_too: false,
        min_hits: 2,
    },
    Topic {
        subject_words: &[
            "sodexo",
            "pluxee",
            "edenred",
            "monizze",
            "cheques-repas",
            "cheque-repas",
            "cheques repas",
            "eco pass",
            "eco-cheque",
            "ticket restaurant",
        ],
        folder_words: &["repas", "edenred", "pluxee", "sodexo", "monizze"],
        people_too: false,
        min_hits: 1,
    },
];

/// One of Thierry's own folders for the theme most of the subjects share,
/// with its full path. Never creates a folder: only an existing one counts.
fn topic_folder(
    subjects: &[&str],
    people: bool,
    folders: &[MailFolder],
    paths: &HashMap<String, (String, bool)>,
) -> Option<(String, String)> {
    if subjects.is_empty() {
        return None;
    }
    // Padded, so a word with a leading space also matches at the start.
    let folded: Vec<String> = subjects.iter().map(|s| format!(" {}", fold(s))).collect();
    TOPICS
        .iter()
        .filter(|t| !people || t.people_too)
        .find_map(|topic| {
            let hits = folded
                .iter()
                .filter(|s| topic.subject_words.iter().any(|w| s.contains(w)))
                .count();
            if hits * 2 <= folded.len() || hits < topic.min_hits {
                return None;
            }
            folder_with_words(topic.folder_words, folders, paths)
        })
}

/// Whether a security topic: such mail goes to his security folder even
/// when a few of the sender's messages sit in another one.
fn is_security_folder(path: &str) -> bool {
    words(path.rsplit(" / ").next().unwrap_or(path))
        .iter()
        .any(|w| w == "securite" || w == "security")
}

/// The biggest of Thierry's folders whose name holds one of `wanted`
/// (accents removed), with its full path.
fn folder_with_words(
    wanted: &[&str],
    folders: &[MailFolder],
    paths: &HashMap<String, (String, bool)>,
) -> Option<(String, String)> {
    folders
        .iter()
        .filter(|f| f.well_known.is_none())
        .filter(|f| words(&f.name).iter().any(|w| wanted.contains(&w.as_str())))
        .filter_map(|f| {
            let (path, catch_all) = paths.get(&f.id)?;
            (!catch_all).then_some((f, path))
        })
        .max_by(|a, b| a.0.total.cmp(&b.0.total).then_with(|| b.1.cmp(a.1)))
        .map(|(f, path)| (f.id.clone(), path.clone()))
}

/// Thierry's family name, from the name on the mail he sent (`Thierry
/// Vanmeeteren` → `vanmeeteren`), when it is long enough to be telling.
fn family_name(sent: &[&MessageMeta]) -> Option<String> {
    let mut tally: HashMap<String, usize> = HashMap::new();
    for m in sent {
        if let Some(last) = m.from_name.as_deref().and_then(|n| words(n).pop()) {
            *tally.entry(last).or_default() += 1;
        }
    }
    tally
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        .map(|(name, _)| name)
        .filter(|name| name.chars().count() >= MIN_NAME_LEN)
}

/// Whether the mail comes from a relative: same family name in the
/// address or the display name.
fn from_family(mail: &[&MessageMeta], family: Option<&str>, me: &HashSet<String>) -> bool {
    let Some(family) = family else {
        return false;
    };
    mail.iter().any(|m| {
        let from = m.from.as_deref().unwrap_or_default().to_lowercase();
        !me.contains(&from)
            && (fold(&from).contains(family)
                || m.from_name
                    .as_deref()
                    .is_some_and(|n| fold(n).contains(family)))
    })
}

/// A delivery failure notice ("mailer-daemon", "postmaster").
fn is_bounce(addresses: &[String]) -> bool {
    addresses.iter().any(|a| {
        let local = local_of(a);
        local.starts_with("mailer-daemon") || local.starts_with("postmaster")
    })
}

/// Days since the Unix epoch of an ISO 8601 date (`2026-12-14...`).
#[must_use]
pub fn day_number(iso: &str) -> Option<i64> {
    let year: i64 = iso.get(0..4)?.parse().ok()?;
    let month: i64 = iso.get(5..7)?.parse().ok()?;
    let day: i64 = iso.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Days from civil, Howard Hinnant's algorithm.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// Today's date (UTC) as `YYYY-MM-DD`.
#[must_use]
pub fn today_iso() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 86_400);
    let days = i64::try_from(days).unwrap_or(0);
    // Civil from days, Howard Hinnant's algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Whether an address looks sent by a machine or a service desk.
fn looks_automatic(local: &str) -> bool {
    [
        "noreply",
        "no-reply",
        "no_reply",
        "donotreply",
        "notification",
        "alert",
        "notify",
        "info",
        "service",
        "support",
        "contact",
        "factur",
        "invoice",
        "billing",
        "newsletter",
        "news",
        "mailer",
        "webmaster",
    ]
    .iter()
    .any(|w| local.contains(w))
}

/// Guesses the category of one group from its addresses and subjects.
fn guess(addresses: &[String], subjects: &[&str], mostly_other: bool) -> (Category, String) {
    for address in addresses {
        let domain = domain_of(address);
        // On a public mail service an address is a person, whatever else
        // its provider sells.
        if is_personal_domain(domain) && !looks_automatic(local_of(address)) {
            continue;
        }
        for category in Category::ALL {
            if let Some(hit) = category.domains().iter().find(|d| domain_hit(domain, d)) {
                return (category, format!("expéditeur reconnu ({hit})"));
            }
        }
    }
    let folded: Vec<String> = subjects.iter().map(|s| fold(s)).collect();
    let mut best: Option<(Category, usize)> = None;
    for category in Category::ALL {
        let hits = folded
            .iter()
            .filter(|s| category.subject_words().iter().any(|w| s.contains(*w)))
            .count();
        if hits * 2 > folded.len() && best.is_none_or(|(_, b)| hits > b) {
            best = Some((category, hits));
        }
    }
    if let Some((category, hits)) = best {
        return (
            category,
            format!("objet de {hits} mail(s) sur {}", folded.len()),
        );
    }
    let bulk = ["newsletter", "news", "promo", "marketing", "offre", "deals"];
    if addresses
        .iter()
        .any(|a| bulk.iter().any(|w| local_of(a).contains(w)))
    {
        return (Category::Newsletters, "adresse d'envoi en masse".to_owned());
    }
    if mostly_other {
        return (
            Category::Newsletters,
            "classé « Autres » par Outlook".to_owned(),
        );
    }
    let robot = [
        "noreply",
        "no-reply",
        "no_reply",
        "donotreply",
        "notification",
        "alert",
        "notify",
    ];
    if addresses
        .iter()
        .any(|a| robot.iter().any(|w| local_of(a).contains(w)))
    {
        return (Category::Notifications, "envoi automatique".to_owned());
    }
    (
        Category::Unsorted,
        "expéditeur inconnu de TriMail : laissé en place, corrige-le pour qu'il apprenne"
            .to_owned(),
    )
}

/// Words a category folder's name may start with: a hint of any category
/// (`Achats & Garanties`) or a word for "the rest" (`Autres achats`).
fn opens_category_name(word: &str) -> bool {
    const REST: [&str; 4] = ["autres", "autre", "divers", "other"];
    REST.contains(&word)
        || Category::ALL
            .iter()
            .any(|c| c.folder_hints().contains(&word))
}

/// A folder named "Brand - what it holds" (`Keolis - RH et administratif`):
/// a dash after a first word that is no category word.
fn is_brand_folder(name: &str, words: &[String], brands: &HashSet<String>) -> bool {
    let dashed = [" - ", " – ", " — "].iter().any(|d| name.contains(d));
    // "Microsoft achat": led by the name of a company that writes to him.
    let branded = words.first().is_some_and(|first| brands.contains(first));
    (dashed || branded)
        && !words
            .first()
            .is_some_and(|first| opens_category_name(first))
}

/// Finds one of Thierry's folders for `name`: first the same name (numbers
/// ignored), then, for a category, the folder whose name holds the most
/// hints of that category and no more of another.
fn existing_folder(
    folders: &[MailFolder],
    name: &str,
    category: Option<Category>,
    brands: &HashSet<String>,
) -> Option<MailFolder> {
    let wanted = bare_name(name);
    if let Some(found) = folders
        .iter()
        .find(|f| f.well_known.is_none() && bare_name(&f.name) == wanted)
    {
        return Some(found.clone());
    }
    let category = category?;
    let hints = category.folder_hints();
    let mut best: Option<(&MailFolder, usize)> = None;
    for folder in folders.iter().filter(|f| f.well_known.is_none()) {
        let w = words(&folder.name);
        // "MediaMarkt - achats et tickets" is MediaMarkt's folder, not the
        // home of every purchase: a name led by a brand is not a category.
        if is_brand_folder(&folder.name, &w, brands) {
            continue;
        }
        let score = w.iter().filter(|w| hints.contains(&w.as_str())).count();
        if score == 0 {
            continue;
        }
        // A folder whose name fits another category better is not this one's.
        let rival = Category::ALL
            .iter()
            .filter(|c| **c != category)
            .map(|c| {
                w.iter()
                    .filter(|w| c.folder_hints().contains(&w.as_str()))
                    .count()
            })
            .max()
            .unwrap_or(0);
        if rival > score {
            continue;
        }
        let better = match best {
            None => true,
            Some((b, s)) => score > s || (score == s && folder.total > b.total),
        };
        if better {
            best = Some((folder, score));
        }
    }
    best.map(|(f, _)| f.clone())
}

/// What one group's rule or guess decides.
struct Decision {
    category: Category,
    reason: String,
    /// Folder name, and the category whose folders may stand in for it.
    folder: Option<(String, Option<Category>)>,
    from_rule: bool,
    trash_all: bool,
}

fn decide(
    rule: Option<&Rule>,
    is_person: bool,
    addresses: &[String],
    subjects: &[&str],
    mostly_other: bool,
) -> Decision {
    let by_rule = |category, reason: &str, folder, trash_all| Decision {
        category,
        reason: reason.to_owned(),
        folder,
        from_rule: true,
        trash_all,
    };
    match rule.map(|r| &r.target) {
        Some(Target::Keep) => by_rule(Category::People, "ta règle : ne pas toucher", None, false),
        Some(Target::Trash) => by_rule(Category::Newsletters, "ta règle : à jeter", None, true),
        Some(Target::Category(c)) => by_rule(
            *c,
            "ta règle",
            c.folder_name().map(|n| (n.to_owned(), Some(*c))),
            false,
        ),
        Some(Target::Folder(name)) => {
            let (c, _) = guess(addresses, subjects, mostly_other);
            by_rule(c, "ta règle", Some((name.clone(), None)), false)
        }
        None if is_person => Decision {
            category: Category::People,
            reason: "tu lui écris : ne bouge pas".to_owned(),
            folder: None,
            from_rule: false,
            trash_all: false,
        },
        None => {
            let (c, why) = guess(addresses, subjects, mostly_other);
            Decision {
                category: c,
                reason: why,
                folder: c.folder_name().map(|n| (n.to_owned(), Some(c))),
                from_rule: false,
                trash_all: false,
            }
        }
    }
}

/// Builds the plan.
///
/// `messages` is every cached message, `folders` the mailbox tree, `rules`
/// Thierry's corrections and `today` an ISO date (`2026-12-14`).
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn analyse(
    messages: &[MessageMeta],
    folders: &[MailFolder],
    rules: &[Rule],
    today: &str,
) -> Plan {
    let today = day_number(today).unwrap_or(0);
    let well_known: HashMap<&str, &str> = folders
        .iter()
        .filter_map(|f| f.well_known.as_deref().map(|w| (f.id.as_str(), w)))
        .collect();
    let names: HashMap<&str, &str> = folders
        .iter()
        .map(|f| (f.id.as_str(), f.name.as_str()))
        .collect();
    // A message synced from a well-known folder carries its name; one moved
    // by TriMail carries the folder id. Both are mapped to the name.
    let role = |folder_id: &str| -> String {
        well_known
            .get(folder_id)
            .map_or_else(|| folder_id.to_owned(), |w| (*w).to_owned())
    };

    let sent: Vec<&MessageMeta> = messages
        .iter()
        .filter(|m| role(&m.folder_id) == "sentitems")
        .collect();
    let mut me: HashSet<String> = sent
        .iter()
        .filter_map(|m| m.from.as_ref().map(|f| f.to_lowercase()))
        .collect();
    // His other mailboxes (Gmail, iCloud…) write under his own full name:
    // mail he sends himself is never someone else's to file.
    let my_names: HashSet<String> = sent
        .iter()
        .filter_map(|m| m.from_name.as_deref())
        .map(|n| words(n).join(" "))
        .filter(|n| n.split(' ').count() >= 2)
        .collect();
    me.extend(
        messages
            .iter()
            .filter(|m| {
                m.from_name
                    .as_deref()
                    .is_some_and(|n| my_names.contains(&words(n).join(" ")))
            })
            .filter_map(|m| m.from.as_ref().map(|f| f.to_lowercase())),
    );
    let family = family_name(&sent);
    let people: HashSet<String> = sent
        .iter()
        .flat_map(|m| m.to.iter().map(|a| a.to_lowercase()))
        .filter(|a| !me.contains(a))
        .collect();

    // Group by organisation; a person Thierry writes to stays on their own.
    let mut by_group: BTreeMap<String, Vec<&MessageMeta>> = BTreeMap::new();
    for message in messages {
        let Some(from) = &message.from else { continue };
        let from = from.to_lowercase();
        if me.contains(&from) || matches!(role(&message.folder_id).as_str(), "sentitems" | "drafts")
        {
            continue;
        }
        let key = if people.contains(&from) {
            from
        } else {
            group_key(&from)
        };
        by_group.entry(key).or_default().push(message);
    }

    // Companies that write to him (`@microsoft.com` → `microsoft`): a
    // folder named after one is that company's, not a category's home.
    let brands: HashSet<String> = by_group
        .keys()
        .filter_map(|k| k.strip_prefix('@'))
        .filter_map(|org| org.split('.').next())
        .map(fold)
        .filter(|n| n.chars().count() >= MIN_NAME_LEN)
        .collect();
    let paths = folder_paths(folders);
    // "00 À vérifier" and the like are waiting rooms: their mail is sorted
    // like the inbox's.
    let to_sort: HashSet<&str> = folders
        .iter()
        .filter(|f| {
            paths.get(&f.id).is_some_and(|(path, _)| {
                path.split(" / ").any(|part| {
                    let bare = bare_name(part);
                    bare.starts_with("a verifier") || bare.starts_with("a trier")
                })
            })
        })
        .map(|f| f.id.as_str())
        .collect();
    let path_of = |id: &str| paths.get(id).map(|(p, _)| p.clone());
    let mut destinations: HashMap<String, Destination> = HashMap::new();
    let mut destination_for = |name: &str, category: Option<Category>| -> Destination {
        let wanted = fold(name.trim());
        destinations
            .entry(bare_name(name))
            .or_insert_with(|| {
                // A full path, as the "Corriger" menu sends it.
                if let Some((id, (path, _))) = paths.iter().find(|(_, (p, _))| fold(p) == wanted) {
                    return Destination::Existing {
                        id: id.clone(),
                        name: path.clone(),
                    };
                }
                match existing_folder(folders, name, category, &brands) {
                    Some(found) => Destination::Existing {
                        name: path_of(&found.id).unwrap_or(found.name),
                        id: found.id,
                    },
                    None => Destination::New {
                        name: name.to_owned(),
                    },
                }
            })
            .clone()
    };

    let mut groups = Vec::new();
    let mut counts: BTreeMap<Category, usize> = BTreeMap::new();
    for (key, mail) in by_group {
        let mut tally: Vec<(String, usize)> = Vec::new();
        for m in &mail {
            let a = m.from.as_deref().unwrap_or_default().to_lowercase();
            match tally.iter_mut().find(|(x, _)| *x == a) {
                Some((_, n)) => *n += 1,
                None => tally.push((a, 1)),
            }
        }
        tally.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let addresses: Vec<String> = tally.into_iter().map(|(a, _)| a).collect();

        // The newest rule covering the group or one of its addresses wins.
        let rule = rules.iter().rev().find(|r| {
            r.sender.trim().eq_ignore_ascii_case(&key) || addresses.iter().any(|a| r.matches(a))
        });
        let subjects: Vec<&str> = mail.iter().filter_map(|m| m.subject.as_deref()).collect();
        let mostly_other = mail.iter().filter(|m| m.other).count() * 2 > mail.len();
        let mut decision = decide(
            rule,
            people.contains(&key),
            &addresses,
            &subjects,
            mostly_other,
        );
        *counts.entry(decision.category).or_default() += mail.len();
        // Where Thierry already files this sender beats a guess, never a rule.
        let mut learned = if decision.from_rule {
            None
        } else {
            learned_folder(&mail, &paths)
        };
        // A person on a public mail service, or a sender TriMail knows for
        // sure, only follows his filing when most of their mail is there:
        // a few messages filed by hand do not decide for all the others.
        let personal = addresses.iter().all(|a| is_personal_domain(domain_of(a)));
        if let Some((_, path, n)) = learned
            && (personal || recognised(&addresses))
            && n * 2 <= mail.len()
        {
            decision.reason = format!(
                "{}, et seulement {n} sur {} rangé(s) dans « {path} »",
                decision.reason,
                mail.len()
            );
            learned = None;
        }
        // Then one of his folders named after the sender beats a category.
        let named = if decision.from_rule
            || learned.is_some()
            || personal
            || decision.category == Category::People
        {
            None
        } else {
            folder_named_after(&key, folders, &paths)
        };
        // A theme of his own folders (school, security) beats a category,
        // and school mail from people he writes to goes there too.
        let mut topic = if decision.from_rule || named.is_some() {
            None
        } else {
            topic_folder(
                &subjects,
                decision.category == Category::People,
                folders,
                &paths,
            )
        };
        // What he filed himself wins, except for security alerts: a few
        // purchases filed by hand do not make the account alerts purchases.
        if learned.is_some() && !topic.as_ref().is_some_and(|(_, p)| is_security_folder(p)) {
            topic = None;
        }
        if topic.is_some() {
            learned = None;
        }
        // Then relatives, who share his family name, go to his family folder.
        if topic.is_none()
            && !decision.from_rule
            && learned.is_none()
            && named.is_none()
            && from_family(&mail, family.as_deref(), &me)
        {
            topic = folder_with_words(&["famille", "family"], folders, &paths);
        }
        if let Some((_, path)) = topic {
            decision.reason = format!("le sujet de ces mails va dans « {path} »");
            decision.folder = Some((path, None));
        }
        let destination = match (learned, named) {
            (Some((id, path, n)), _) => {
                decision.reason = format!("tu en as déjà rangé {n} dans « {path} »");
                Some(Destination::Existing {
                    id: id.to_owned(),
                    name: path.to_owned(),
                })
            }
            (None, Some((id, path))) => {
                decision.reason = format!("un de tes dossiers porte son nom : « {path} »");
                Some(Destination::Existing { id, name: path })
            }
            (None, None) => decision
                .folder
                .as_ref()
                .map(|(name, cat)| destination_for(name, *cat)),
        };

        let mut moves = Vec::new();
        let mut flagged = 0;
        let mut in_place = 0;
        let mut elsewhere: BTreeMap<String, usize> = BTreeMap::new();
        if let Some(dest) = &destination {
            for m in &mail {
                let already = match dest {
                    Destination::Existing { id, .. } => &m.folder_id == id,
                    Destination::New { .. } => false,
                };
                if m.flagged {
                    flagged += 1;
                } else if already {
                    in_place += 1;
                } else if !MOVABLE.contains(&role(&m.folder_id).as_str())
                    && !to_sort.contains(m.folder_id.as_str())
                {
                    let name = path_of(&m.folder_id).unwrap_or_else(|| {
                        names
                            .get(m.folder_id.as_str())
                            .copied()
                            .unwrap_or("un autre dossier")
                            .to_owned()
                    });
                    *elsewhere.entry(name).or_default() += 1;
                } else {
                    moves.push(PlannedMove {
                        id: m.id.clone(),
                        from_folder: m.folder_id.clone(),
                    });
                }
            }
        }

        let mut cleanup = Vec::new();
        let mut old_promos_filed = 0;
        let promos = decision.category == Category::Newsletters && !decision.from_rule;
        // Any other company may send a promotion now and then: an old one
        // is offered too, unless the sender matters (bank, insurer, State…).
        let stray_promos =
            !decision.from_rule && STRAY_PROMO_CATEGORIES.contains(&decision.category);
        // Old delivery failure notices are noise too.
        let bounces = !decision.from_rule && is_bounce(&addresses);
        if decision.trash_all || promos || stray_promos || bounces {
            for m in &mail {
                // A bounce is judged on its own sender, never on its group's.
                let bounce = m
                    .from
                    .as_ref()
                    .is_some_and(|f| is_bounce(std::slice::from_ref(f)));
                if !(decision.trash_all || promos || bounce)
                    && !(stray_promos && is_promo_subject(m.subject.as_deref()))
                {
                    continue;
                }
                let old = m
                    .received
                    .as_deref()
                    .and_then(day_number)
                    .is_some_and(|d| today - d > OLD_PROMO_DAYS);
                let quarantined = names
                    .get(m.folder_id.as_str())
                    .is_some_and(|n| bare_name(n).starts_with("trimail"));
                if !(decision.trash_all || old)
                    || m.flagged
                    || quarantined
                    || role(&m.folder_id) == "deleteditems"
                {
                    continue;
                }
                // An old promotion Thierry filed himself is his choice, like
                // in the "À ranger" step: only his own "à jeter" rule reaches it.
                let filed = !MOVABLE.contains(&role(&m.folder_id).as_str())
                    && !to_sort.contains(m.folder_id.as_str());
                if filed && !decision.trash_all {
                    old_promos_filed += 1;
                    continue;
                }
                cleanup.push(PlannedMove {
                    id: m.id.clone(),
                    from_folder: m.folder_id.clone(),
                });
            }
        }

        let mut notes = Vec::new();
        if in_place > 0 {
            notes.push(format!("{in_place} déjà dans le bon dossier"));
        }
        for (name, n) in &elsewhere {
            notes.push(format!("{n} déjà rangé(s) par toi dans « {name} »"));
        }
        if flagged > 0 {
            notes.push(if flagged == 1 {
                "1 avec drapeau, qui ne bouge pas".to_owned()
            } else {
                format!("{flagged} avec drapeau, qui ne bougent pas")
            });
        }
        if old_promos_filed > 0 {
            notes.push(format!(
                "{old_promos_filed} vieille(s) promo(s) rangée(s) par toi, non proposée(s) à jeter"
            ));
        }
        let stay_note = (!notes.is_empty()).then(|| notes.join(", "));

        groups.push(SenderGroup {
            name: mail.iter().find_map(|m| m.from_name.clone()),
            addresses,
            category: decision.category,
            reason: decision.reason,
            from_rule: decision.from_rule,
            total: mail.len(),
            unread: mail.iter().filter(|m| !m.is_read).count(),
            last_received: mail.iter().filter_map(|m| m.received.clone()).max(),
            destination,
            stay_note,
            moves,
            cleanup,
            address: key,
        });
    }
    groups.sort_by(|a, b| {
        b.total
            .cmp(&a.total)
            .then_with(|| a.address.cmp(&b.address))
    });

    let mut new_folders: Vec<String> = groups
        .iter()
        .filter(|g| !g.moves.is_empty())
        .filter_map(|g| match &g.destination {
            Some(Destination::New { name }) => Some(name.clone()),
            _ => None,
        })
        .collect();
    new_folders.sort();
    new_folders.dedup();

    Plan {
        analysed: messages.len(),
        move_count: groups.iter().map(|g| g.moves.len()).sum(),
        new_folders,
        by_category: Category::ALL
            .iter()
            .map(|c| (*c, counts.get(c).copied().unwrap_or(0)))
            .filter(|(_, n)| *n > 0)
            .collect(),
        cleanup_count: groups.iter().map(|g| g.cleanup.len()).sum(),
        groups,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(id: &str, folder: &str, from: &str, subject: &str, received: &str) -> MessageMeta {
        MessageMeta {
            id: id.to_owned(),
            folder_id: folder.to_owned(),
            from: Some(from.to_owned()),
            from_name: None,
            to: Vec::new(),
            other: false,
            subject: Some(subject.to_owned()),
            received: Some(received.to_owned()),
            is_read: true,
            flagged: false,
        }
    }

    fn folder(id: &str, name: &str, well_known: Option<&str>) -> MailFolder {
        MailFolder {
            id: id.to_owned(),
            name: name.to_owned(),
            parent_id: None,
            well_known: well_known.map(str::to_owned),
            total: 0,
            unread: 0,
        }
    }

    /// Folder names seen in Thierry's mailbox (names only, no mail).
    fn thierry_folders() -> Vec<MailFolder> {
        vec![
            folder("F02", "02 Assurances", None),
            folder("F03", "03 Santé & Mutuelle", None),
            folder("F06", "06 Achats & Garanties", None),
            folder("F09", "09 Newsletters & Abonnements", None),
        ]
    }

    fn group<'a>(plan: &'a Plan, key: &str) -> &'a SenderGroup {
        plan.groups
            .iter()
            .find(|g| g.address == key)
            .unwrap_or_else(|| panic!("no group {key}"))
    }

    fn dest(plan: &Plan, key: &str) -> Option<String> {
        group(plan, key)
            .destination
            .as_ref()
            .map(|d| d.name().to_owned())
    }

    const TODAY: &str = "2026-12-14";

    #[test]
    fn day_numbers() {
        assert_eq!(day_number("1970-01-01"), Some(0));
        assert_eq!(day_number("2026-12-14T10:00:00Z"), Some(20_801));
        assert_eq!(day_number("nope"), None);
        let today = today_iso();
        assert!(day_number(&today).is_some_and(|d| d > 20_000), "{today}");
    }

    #[test]
    fn brands_match_whole_labels_not_substrings() {
        // Case 1: fastspring.com and instant-gaming.com are not ING.
        assert!(!domain_hit("fastspring.com", "ing.com"));
        assert!(!domain_hit("email.instant-gaming.com", "ing.com"));
        assert!(domain_hit("mail.ing.com", "ing.com"));
        assert!(domain_hit("amazon.com.be", "amazon"));
        assert!(!domain_hit("notamazon.be", "amazon"));
        let messages = vec![
            mail(
                "1",
                "inbox",
                "mailer@fastspring.com",
                "Your order",
                "2026-12-01",
            ),
            mail(
                "2",
                "inbox",
                "noreply@email.instant-gaming.com",
                "Commande",
                "2026-12-01",
            ),
            mail("3", "inbox", "service@paypal.be", "Paiement", "2026-12-01"),
            mail("4", "inbox", "noreply@bpost.be", "Colis", "2026-12-01"),
        ];
        let plan = analyse(&messages, &thierry_folders(), &[], TODAY);
        assert_eq!(group(&plan, "@fastspring.com").category, Category::Orders);
        // A game store: with the games, not every order.
        assert_eq!(
            group(&plan, "@instant-gaming.com").category,
            Category::Games
        );
        assert_eq!(group(&plan, "@paypal.be").category, Category::Bank);
        assert_eq!(group(&plan, "@bpost.be").category, Category::Orders);
        for key in [
            "@fastspring.com",
            "@instant-gaming.com",
            "@paypal.be",
            "@bpost.be",
        ] {
            assert_ne!(dest(&plan, key).as_deref(), Some("02 Assurances"), "{key}");
        }
        assert_eq!(dest(&plan, "@paypal.be").as_deref(), Some("Banque"));
        assert_eq!(
            dest(&plan, "@bpost.be").as_deref(),
            Some("06 Achats & Garanties")
        );
    }

    #[test]
    fn public_services_go_to_administration_not_health() {
        // Case 2: My eBox and SPF Finances.
        let messages = vec![
            mail(
                "1",
                "inbox",
                "noreply@ebox.fgov.be",
                "Nouveau document",
                "2026-12-01",
            ),
            mail(
                "2",
                "inbox",
                "info@minfin.fgov.be",
                "Avertissement",
                "2026-12-01",
            ),
            mail(
                "3",
                "inbox",
                "info@solidaris.be",
                "Remboursement",
                "2026-12-01",
            ),
            mail("4", "inbox", "webmaster@ethias.be", "Contrat", "2026-12-01"),
        ];
        let plan = analyse(&messages, &thierry_folders(), &[], TODAY);
        assert_eq!(group(&plan, "@fgov.be").category, Category::Admin);
        assert_eq!(group(&plan, "@fgov.be").total, 2);
        assert_eq!(dest(&plan, "@fgov.be").as_deref(), Some("Administration"));
        assert_eq!(
            dest(&plan, "@solidaris.be").as_deref(),
            Some("03 Santé & Mutuelle")
        );
        assert_eq!(dest(&plan, "@ethias.be").as_deref(), Some("02 Assurances"));
    }

    #[test]
    fn bills_get_a_bills_folder_not_newsletters() {
        // Case 3: utilities are bills, even next to "09 Newsletters & Abonnements".
        let messages = vec![
            mail(
                "1",
                "inbox",
                "facture@proximus.be",
                "Votre facture",
                "2026-12-01",
            ),
            mail(
                "2",
                "inbox",
                "noreply@luminus.be",
                "Votre facture",
                "2026-12-01",
            ),
            mail("3", "inbox", "info@voo.be", "Votre facture", "2026-12-01"),
            mail("4", "inbox", "factures@swde.be", "Facture", "2026-12-01"),
            mail("5", "inbox", "billing@orange.be", "Facture", "2026-12-01"),
        ];
        let plan = analyse(&messages, &thierry_folders(), &[], TODAY);
        for key in [
            "@proximus.be",
            "@luminus.be",
            "info@voo.be",
            "@swde.be",
            "@orange.be",
        ] {
            assert_eq!(group(&plan, key).category, Category::Bills, "{key}");
            assert_eq!(dest(&plan, key).as_deref(), Some("Factures"), "{key}");
        }
        assert_eq!(plan.new_folders, vec!["Factures".to_owned()]);
    }

    #[test]
    fn one_organisation_one_decision() {
        // Case 4: every MediaMarkt address is one group.
        let messages = vec![
            mail(
                "1",
                "inbox",
                "contact.be@news-be.mediamarkt.be",
                "Promo",
                "2026-12-01",
            ),
            mail(
                "2",
                "inbox",
                "mediamarkt@mediamarkt.be",
                "Votre commande",
                "2026-12-01",
            ),
            mail(
                "3",
                "inbox",
                "auto-confirm@amazon.com.be",
                "Commande",
                "2026-12-01",
            ),
        ];
        let plan = analyse(&messages, &thierry_folders(), &[], TODAY);
        let mm = group(&plan, "@mediamarkt.be");
        assert_eq!(mm.total, 2);
        assert_eq!(mm.addresses.len(), 2);
        assert_eq!(mm.moves.len(), 2);
        assert_eq!(group(&plan, "@amazon.com.be").total, 1);
        assert_eq!(organisation("a.b.example.co.uk"), "example.co.uk");
        assert_eq!(organisation("be"), "be");
    }

    #[test]
    fn own_address_is_never_a_sender() {
        // Case 5: Thierry's own address.
        let mut sent = mail(
            "s",
            "sentitems",
            "thierry@hotmail.com",
            "Salut",
            "2026-12-01",
        );
        sent.to = vec!["ami@gmail.com".to_owned(), "thierry@hotmail.com".to_owned()];
        let messages = vec![
            sent,
            mail("1", "inbox", "thierry@hotmail.com", "Note", "2026-12-01"),
            mail("2", "inbox", "ami@gmail.com", "Coucou", "2026-12-01"),
        ];
        let plan = analyse(&messages, &[], &[], TODAY);
        assert!(
            plan.groups
                .iter()
                .all(|g| g.address != "thierry@hotmail.com")
        );
        assert_eq!(group(&plan, "ami@gmail.com").category, Category::People);
    }

    #[test]
    fn mail_that_stays_says_why() {
        // Case 6: "Ne bouge pas" is explained.
        let mut flagged = mail("3", "inbox", "x@mediamarkt.be", "Garantie", "2026-12-01");
        flagged.flagged = true;
        let messages = vec![
            mail("1", "F06", "x@mediamarkt.be", "Commande", "2026-12-01"),
            mail("2", "F03", "x@mediamarkt.be", "Commande", "2026-12-01"),
            flagged,
        ];
        let plan = analyse(&messages, &thierry_folders(), &[], TODAY);
        let g = group(&plan, "@mediamarkt.be");
        assert!(g.moves.is_empty());
        let note = g.stay_note.clone().unwrap_or_default();
        assert!(note.contains("1 déjà dans le bon dossier"), "{note}");
        assert!(note.contains("« 03 Santé & Mutuelle »"), "{note}");
        assert!(note.contains("1 avec drapeau, qui ne bouge pas"), "{note}");
        let unknown = analyse(
            &[mail("9", "inbox", "bob@acme.example", "Hi", "2026-12-01")],
            &[],
            &[],
            TODAY,
        );
        assert!(unknown.groups[0].reason.contains("inconnu"));
    }

    #[test]
    fn existing_folders_are_matched_by_meaning() {
        let f = thierry_folders();
        let pick = |c: Category| {
            existing_folder(&f, c.folder_name().unwrap_or(""), Some(c), &HashSet::new())
                .map(|x| x.name)
        };
        assert_eq!(pick(Category::Insurance).as_deref(), Some("02 Assurances"));
        assert_eq!(
            pick(Category::Health).as_deref(),
            Some("03 Santé & Mutuelle")
        );
        assert_eq!(
            pick(Category::Orders).as_deref(),
            Some("06 Achats & Garanties")
        );
        assert_eq!(
            pick(Category::Newsletters).as_deref(),
            Some("09 Newsletters & Abonnements")
        );
        assert_eq!(pick(Category::Bank), None);
        assert_eq!(pick(Category::Bills), None);
        assert_eq!(pick(Category::Admin), None);
    }

    #[test]
    fn a_folder_named_after_a_sender_is_not_the_home_of_its_category() {
        let mut big = folder("Fz", "Zorglubsoft achat", None);
        big.total = 500;
        let folders = vec![
            folder("Fa", "Achats & Garanties", None),
            folder("Fr", "Autres achats & tickets", None),
            big,
        ];
        let messages = vec![
            mail(
                "1",
                "Fz",
                "store@zorglubsoft.com",
                "Votre achat",
                "2026-10-01",
            ),
            mail(
                "2",
                "inbox",
                "colis@ups.com",
                "Votre colis arrive",
                "2026-11-01",
            ),
        ];
        let plan = analyse(&messages, &folders, &[], TODAY);
        let home = dest(&plan, "@ups.com");
        assert!(home.is_some());
        assert_ne!(home.as_deref(), Some("Zorglubsoft achat"));
    }

    #[test]
    fn a_brand_folder_is_not_the_home_of_its_category() {
        let mut f = thierry_folders();
        let mut brand = |id: &str, name: &str, parent: &str, total: u64| {
            let mut x = folder(id, name, None);
            x.parent_id = Some(parent.to_owned());
            x.total = total;
            f.push(x);
        };
        brand("F06a", "MediaMarkt - achats et tickets", "F06", 50);
        brand("F05a", "Wikipower - achat groupé énergie", "F05", 50);
        brand("F01a", "Keolis - RH et administratif", "F01", 50);
        brand("F06b", "Autres achats & tickets", "F06", 1);
        let pick = |c: Category| {
            existing_folder(&f, c.folder_name().unwrap_or(""), Some(c), &HashSet::new())
                .map(|x| x.name)
        };
        // The "rest of the purchases" folder is a fine home for them.
        assert_eq!(
            pick(Category::Orders).as_deref(),
            Some("Autres achats & tickets")
        );
        assert_eq!(pick(Category::Bills), None);
        assert_eq!(pick(Category::Admin), None);
    }

    #[test]
    fn old_adverts_of_any_company_are_offered_for_the_bin() {
        let messages = vec![
            mail(
                "1",
                "inbox",
                "service@ikea.com",
                "Vente flash : -30 %",
                "2022-03-01",
            ),
            mail(
                "2",
                "inbox",
                "service@ikea.com",
                "Votre commande est expédiée",
                "2022-03-02",
            ),
            mail(
                "3",
                "inbox",
                "service@ikea.com",
                "Soldes d'hiver",
                "2026-12-01",
            ),
            mail(
                "4",
                "inbox",
                "info@belfius.be",
                "Promo sur nos comptes",
                "2022-03-01",
            ),
        ];
        let plan = analyse(&messages, &thierry_folders(), &[], TODAY);
        let trash: Vec<&str> = plan
            .groups
            .iter()
            .flat_map(|g| g.cleanup.iter().map(|p| p.id.as_str()))
            .collect();
        // Only the old advert: not the order, not the recent sale.
        assert_eq!(trash, vec!["1"]);
    }

    fn sent_by_me(to: &[&str]) -> MessageMeta {
        let mut m = mail("s1", "sentitems", "moi@exemple.be", "Re", "2026-12-01");
        m.from_name = Some("Jean Exemplaire".to_owned());
        m.to = to.iter().map(|a| (*a).to_owned()).collect();
        m
    }

    fn home_folders() -> Vec<MailFolder> {
        let mut f = thierry_folders();
        f.push(folder("F08s", "Sécurité & comptes", None));
        f.push(folder("F11e", "Scolarité & école", None));
        f.push(folder("F11f", "Famille & correspondance", None));
        f.push(folder("F06m", "Boutique Exemple", None));
        f
    }

    #[test]
    fn courses_and_meal_vouchers_find_their_folders() {
        let mut folders = home_folders();
        folders.push(folder("F10a", "Autres formations & cours en ligne", None));
        folders.push(folder("F01e", "Edenred - chèques-repas", None));
        let messages = vec![
            mail(
                "1",
                "inbox",
                "info@cours-zorglub.fr",
                "Merci d'avoir choisi ce tuto !",
                "2026-11-01",
            ),
            mail(
                "2",
                "inbox",
                "info@cours-zorglub.fr",
                "Votre formation Python",
                "2026-11-02",
            ),
            mail(
                "3",
                "inbox",
                "carte@titres-zorglub.be",
                "Sodexo Card : vos e-Eco Pass",
                "2026-11-03",
            ),
            mail(
                "4",
                "inbox",
                "compte@coffre-zorglub.com",
                "Informations concernant votre compte",
                "2026-11-04",
            ),
        ];
        let plan = analyse(&messages, &folders, &[], TODAY);
        assert_eq!(
            dest(&plan, "@cours-zorglub.fr").as_deref(),
            Some("Autres formations & cours en ligne")
        );
        assert_eq!(
            dest(&plan, "@titres-zorglub.be").as_deref(),
            Some("Edenred - chèques-repas")
        );
        // "Informations" holds "formation" but is no course.
        assert_ne!(
            dest(&plan, "@coffre-zorglub.com").as_deref(),
            Some("Autres formations & cours en ligne")
        );
    }

    #[test]
    fn his_other_mailboxes_are_never_senders() {
        let mut gmail = mail("1", "archive", "jean.ex@gmail.com", "Note", "2026-11-01");
        gmail.from_name = Some("jean Exemplaire".to_owned());
        let mut icloud = mail("2", "inbox", "jean@icloud.com", "Photos", "2026-11-02");
        icloud.from_name = Some("Jean EXEMPLAIRE".to_owned());
        // A relative shares only the family name: still a sender.
        let mut sister = mail("3", "inbox", "marie@gmail.com", "Coucou", "2026-11-03");
        sister.from_name = Some("Marie Exemplaire".to_owned());
        let messages = vec![sent_by_me(&["ami@exemple.be"]), gmail, icloud, sister];
        let plan = analyse(&messages, &home_folders(), &[], TODAY);
        assert!(plan.groups.iter().all(|g| {
            g.addresses
                .iter()
                .all(|a| a != "jean.ex@gmail.com" && a != "jean@icloud.com")
        }));
        assert!(
            plan.groups
                .iter()
                .any(|g| g.addresses.iter().any(|a| a == "marie@gmail.com"))
        );
    }

    #[test]
    fn one_lone_subject_is_not_a_school_or_course_theme() {
        let mut folders = home_folders();
        folders.push(folder("F10a", "Autres formations & cours en ligne", None));
        let messages = vec![
            mail(
                "1",
                "inbox",
                "info@eaux-zorglub.be",
                "Horaire de la période de relève",
                "2026-11-01",
            ),
            mail(
                "2",
                "inbox",
                "news@outils-zorglub.com",
                "Notre nouveau tuto",
                "2026-11-02",
            ),
            mail(
                "3",
                "inbox",
                "help@app-zorglub.io",
                "Verify your email",
                "2026-11-03",
            ),
        ];
        let plan = analyse(&messages, &folders, &[], TODAY);
        assert_ne!(
            dest(&plan, "@eaux-zorglub.be").as_deref(),
            Some("Scolarité & école")
        );
        assert_ne!(
            dest(&plan, "@outils-zorglub.com").as_deref(),
            Some("Autres formations & cours en ligne")
        );
        // A security code is clear on its own.
        assert_eq!(
            dest(&plan, "@app-zorglub.io").as_deref(),
            Some("Sécurité & comptes")
        );
    }

    #[test]
    fn school_mail_goes_to_the_school_folder_even_from_people() {
        let messages = vec![
            sent_by_me(&["prof@ecole-exemple.be"]),
            mail(
                "1",
                "inbox",
                "prof@ecole-exemple.be",
                "Devoir de math",
                "2026-11-01",
            ),
            mail(
                "2",
                "inbox",
                "prof@ecole-exemple.be",
                "Bulletin du 2e trimestre",
                "2026-11-02",
            ),
            mail(
                "3",
                "inbox",
                "prof@ecole-exemple.be",
                "Bonjour",
                "2026-11-03",
            ),
        ];
        let plan = analyse(&messages, &home_folders(), &[], TODAY);
        assert_eq!(
            dest(&plan, "prof@ecole-exemple.be").as_deref(),
            Some("Scolarité & école")
        );
    }

    #[test]
    fn relatives_go_to_the_family_folder() {
        let messages = vec![
            sent_by_me(&["cousine@exemple.be"]),
            mail(
                "1",
                "inbox",
                "lea.exemplaire@zorglub.be",
                "Photos",
                "2026-11-01",
            ),
        ];
        let mut m = messages;
        m[1].from_name = Some("Léa Exemplaire".to_owned());
        let plan = analyse(&m, &home_folders(), &[], TODAY);
        assert_eq!(
            dest(&plan, "@zorglub.be").as_deref(),
            Some("Famille & correspondance")
        );
    }

    #[test]
    fn security_alerts_leave_a_shop_folder_filed_by_hand() {
        let messages = vec![
            mail(
                "1",
                "F06m",
                "achat@boutique-exemple.be",
                "Votre achat",
                "2026-10-01",
            ),
            mail(
                "2",
                "F06m",
                "achat@boutique-exemple.be",
                "Votre achat",
                "2026-10-02",
            ),
            mail(
                "3",
                "inbox",
                "alerte@boutique-exemple.be",
                "Alerte de sécurité",
                "2026-11-01",
            ),
            mail(
                "4",
                "inbox",
                "alerte@boutique-exemple.be",
                "Nouvelle connexion",
                "2026-11-02",
            ),
            mail(
                "5",
                "inbox",
                "alerte@boutique-exemple.be",
                "Mot de passe modifié",
                "2026-11-03",
            ),
        ];
        let plan = analyse(&messages, &home_folders(), &[], TODAY);
        assert_eq!(
            dest(&plan, "@boutique-exemple.be").as_deref(),
            Some("Sécurité & comptes")
        );
    }

    #[test]
    fn a_bounce_never_drags_its_group_to_the_bin() {
        let messages = vec![
            mail(
                "1",
                "inbox",
                "postmaster@service-exemple.be",
                "Undeliverable",
                "2022-01-01",
            ),
            mail(
                "2",
                "inbox",
                "compte@service-exemple.be",
                "Votre contrat",
                "2022-01-02",
            ),
        ];
        let plan = analyse(&messages, &home_folders(), &[], TODAY);
        let trash: Vec<&str> = plan
            .groups
            .iter()
            .flat_map(|g| g.cleanup.iter().map(|p| p.id.as_str()))
            .collect();
        assert_eq!(trash, vec!["1"]);
    }

    #[test]
    fn games_and_utilities_find_their_folders() {
        let mut f = thierry_folders();
        let mut add = |id: &str, name: &str| f.push(folder(id, name, None));
        add("F05", "05 Logement & Fournisseurs");
        add("F07", "07 Jeux & Loisirs");
        add("F04a", "Attestations fiscales");
        add("F05a", "Wikipower - achat groupé énergie");
        let pick = |c: Category| {
            existing_folder(&f, c.folder_name().unwrap_or(""), Some(c), &HashSet::new())
                .map(|x| x.name)
        };
        assert_eq!(pick(Category::Games).as_deref(), Some("07 Jeux & Loisirs"));
        assert_eq!(
            pick(Category::Bills).as_deref(),
            Some("05 Logement & Fournisseurs")
        );
        assert_eq!(
            pick(Category::Admin).as_deref(),
            Some("Attestations fiscales")
        );
    }

    #[test]
    fn rules_win_and_cover_the_whole_organisation() {
        let messages = vec![
            mail("1", "inbox", "promo@shop.be", "Soldes", "2026-12-01"),
            mail("2", "inbox", "boss@work.be", "Planning", "2026-12-01"),
            mail("3", "inbox", "news@spam.be", "Offre", "2026-12-01"),
            mail("4", "inbox", "x@ins.be", "Contrat", "2026-12-01"),
        ];
        let rule = |sender: &str, target| Rule {
            sender: sender.to_owned(),
            target,
        };
        let rules = vec![
            rule("@shop.be", Target::Keep),
            rule("boss@work.be", Target::Folder("Travail".to_owned())),
            rule("@spam.be", Target::Trash),
            rule("@ins.be", Target::Folder("02 Assurances".to_owned())),
        ];
        let plan = analyse(&messages, &thierry_folders(), &rules, TODAY);
        assert!(plan.groups.iter().all(|g| g.from_rule));
        assert!(group(&plan, "@shop.be").moves.is_empty());
        assert_eq!(dest(&plan, "@work.be").as_deref(), Some("Travail"));
        assert_eq!(plan.new_folders, vec!["Travail".to_owned()]);
        let spam = group(&plan, "@spam.be");
        assert!(spam.moves.is_empty());
        assert_eq!(spam.cleanup.len(), 1);
        assert_eq!(
            group(&plan, "@ins.be").destination,
            Some(Destination::Existing {
                id: "F02".to_owned(),
                name: "02 Assurances".to_owned()
            })
        );
    }

    #[test]
    fn old_promotions_are_only_offered() {
        let mut old = mail("1", "inbox", "newsletter@brand.com", "Soldes", "2024-01-01");
        old.other = true;
        let plan = analyse(&[old], &[], &[], TODAY);
        assert_eq!(plan.groups[0].category, Category::Newsletters);
        assert_eq!(plan.cleanup_count, 1);
        assert_eq!(plan.groups[0].cleanup.len(), 1);
    }

    #[test]
    fn old_promotions_filed_by_thierry_are_not_offered() {
        let mut folders = thierry_folders();
        folders.push(folder("F00", "00 À vérifier", None));
        let messages = vec![
            // Same newsletter: one in the inbox, one filed by hand in a
            // health folder, one waiting in "00 À vérifier".
            mail(
                "1",
                "inbox",
                "newsletter@journal.be",
                "Soldes",
                "2024-01-01",
            ),
            mail("2", "F03", "newsletter@journal.be", "Soldes", "2024-02-01"),
            mail("3", "F00", "newsletter@journal.be", "Soldes", "2024-03-01"),
        ];
        let plan = analyse(&messages, &folders, &[], TODAY);
        let journal = group(&plan, "@journal.be");
        let ids: Vec<&str> = journal.cleanup.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["1", "3"]);
        assert!(
            journal
                .stay_note
                .as_deref()
                .is_some_and(|n| n.contains("1 vieille(s) promo(s) rangée(s) par toi")),
            "{:?}",
            journal.stay_note
        );

        // His own "à jeter" rule still reaches every folder.
        let rules = vec![Rule {
            sender: "@journal.be".to_owned(),
            target: Target::Trash,
        }];
        let plan = analyse(&messages, &folders, &rules, TODAY);
        assert_eq!(group(&plan, "@journal.be").cleanup.len(), 3);
    }

    #[test]
    fn domain_rules_match_subdomains_only() {
        let rule = Rule {
            sender: "@shop.be".to_owned(),
            target: Target::Keep,
        };
        assert!(rule.matches("a@shop.be"));
        assert!(rule.matches("a@mail.shop.be"));
        assert!(!rule.matches("a@notshop.be"));
    }

    #[test]
    fn people_on_isp_domains_are_not_bills() {
        let mut sent = mail("s", "sentitems", "me@hotmail.com", "Salut", "2026-12-01");
        sent.to = vec!["jean@telenet.be".to_owned()];
        let messages = vec![
            sent,
            mail("1", "inbox", "jean@telenet.be", "Coucou", "2026-12-01"),
            mail("2", "inbox", "marie@voo.be", "Souper", "2026-12-01"),
        ];
        let plan = analyse(&messages, &[], &[], TODAY);
        assert_eq!(group(&plan, "jean@telenet.be").category, Category::People);
        assert_ne!(group(&plan, "marie@voo.be").category, Category::Bills);
    }

    fn child(id: &str, name: &str, parent: &str) -> MailFolder {
        MailFolder {
            parent_id: Some(parent.to_owned()),
            ..folder(id, name, None)
        }
    }

    #[test]
    fn learns_where_thierry_already_files_a_sender() {
        let mut folders = thierry_folders();
        folders.push(child("F02E", "Ethias", "F02"));
        folders.push(folder("F00", "00 À vérifier – classement manuel", None));
        folders.push(folder("F99", "99 Archives", None));
        folders.push(folder("INBOX", "Boîte de réception", Some("inbox")));
        let messages = vec![
            // Ethias: two already filed in the sub-folder, one in the inbox,
            // one waiting in "00 À vérifier".
            mail("1", "F02E", "contrat@ethias.be", "Contrat", "2026-01-01"),
            mail("2", "F02E", "info@ethias.be", "Avenant", "2026-02-01"),
            mail("3", "INBOX", "info@ethias.be", "Échéance", "2026-12-01"),
            mail("4", "F00", "info@ethias.be", "Rappel", "2026-12-02"),
            // Catch-all folders teach nothing.
            mail("5", "F99", "news@shop.be", "Promo", "2026-01-01"),
            mail("6", "F99", "news@shop.be", "Promo", "2026-01-02"),
            mail("7", "INBOX", "news@shop.be", "Promo", "2026-12-01"),
        ];
        let plan = analyse(&messages, &folders, &[], TODAY);
        let ethias = group(&plan, "@ethias.be");
        assert_eq!(
            ethias.destination,
            Some(Destination::Existing {
                id: "F02E".to_owned(),
                name: "02 Assurances / Ethias".to_owned(),
            })
        );
        assert!(
            ethias.reason.contains("02 Assurances / Ethias"),
            "{}",
            ethias.reason
        );
        let moved: Vec<&str> = ethias.moves.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(moved, vec!["3", "4"]);
        assert_eq!(
            ethias.stay_note.as_deref(),
            Some("2 déjà dans le bon dossier")
        );
        let shop = group(&plan, "@shop.be");
        assert_ne!(
            shop.destination.as_ref().map(Destination::name),
            Some("99 Archives")
        );
    }

    #[test]
    fn a_few_filed_mails_do_not_decide_for_a_person() {
        let mut folders = thierry_folders();
        folders.push(folder("F08", "08 Informatique", None));
        folders.push(child("F08P", "Projet Exemple", "F08"));
        folders.push(folder("INBOX", "Boîte de réception", Some("inbox")));
        let mut messages = Vec::new();
        // A friend on a public mail service: 2 filed by hand, 5 in the inbox.
        for i in 0..7 {
            let at = if i < 2 { "F08P" } else { "INBOX" };
            messages.push(mail(
                &format!("a{i}"),
                at,
                "camille.exemple@gmail.com",
                "Coucou",
                "2026-11-01",
            ));
        }
        // Another friend whose mail Thierry clearly files: 3 of 4.
        for i in 0..4 {
            let at = if i < 3 { "F08P" } else { "INBOX" };
            messages.push(mail(
                &format!("b{i}"),
                at,
                "alex.exemple@gmail.com",
                "Projet",
                "2026-11-01",
            ));
        }
        let plan = analyse(&messages, &folders, &[], TODAY);
        let camille = group(&plan, "camille.exemple@gmail.com");
        assert_eq!(camille.destination, None);
        assert!(camille.moves.is_empty());
        assert!(
            camille.reason.contains("seulement 2 sur 7"),
            "{}",
            camille.reason
        );
        assert_eq!(
            dest(&plan, "alex.exemple@gmail.com").as_deref(),
            Some("08 Informatique / Projet Exemple")
        );
    }

    #[test]
    fn a_known_social_network_is_not_family_mail() {
        let mut folders = thierry_folders();
        folders.push(folder("F11", "11 Personnel", None));
        folders.push(child("F11F", "Famille & correspondance", "F11"));
        folders.push(folder("INBOX", "Boîte de réception", Some("inbox")));
        let mut messages = Vec::new();
        for i in 0..6 {
            let at = if i < 2 { "F11F" } else { "INBOX" };
            messages.push(mail(
                &format!("{i}"),
                at,
                "notification@facebookmail.com",
                "Nouvelle publication",
                "2026-11-01",
            ));
        }
        let plan = analyse(&messages, &folders, &[], TODAY);
        let meta = group(&plan, "@facebookmail.com");
        assert_eq!(meta.category, Category::Social);
        assert_eq!(
            dest(&plan, "@facebookmail.com").as_deref(),
            Some("Réseaux sociaux")
        );
    }

    #[test]
    fn a_folder_named_after_the_sender_wins_over_a_category() {
        let mut folders = thierry_folders();
        folders.push(folder("F05", "05 Logement & Fournisseurs", None));
        folders.push(child("F05Z", "Exempla – documents fournisseurs", "F05"));
        folders.push(folder("F12", "12 Projets ABC", None));
        folders.push(folder("INBOX", "Boîte de réception", Some("inbox")));
        let messages = vec![
            mail(
                "1",
                "INBOX",
                "noreply@exempla.be",
                "Nouveau document",
                "2026-11-01",
            ),
            // Too short a name to trust a match on folder words.
            mail("2", "INBOX", "noreply@abc.be", "Votre code", "2026-11-01"),
        ];
        let plan = analyse(&messages, &folders, &[], TODAY);
        let exempla = group(&plan, "@exempla.be");
        assert_eq!(
            exempla.destination,
            Some(Destination::Existing {
                id: "F05Z".to_owned(),
                name: "05 Logement & Fournisseurs / Exempla – documents fournisseurs".to_owned(),
            })
        );
        assert_eq!(exempla.moves.len(), 1);
        assert_eq!(dest(&plan, "@abc.be").as_deref(), Some("Notifications"));
    }

    #[test]
    fn a_rule_can_name_a_sub_folder_by_its_path() {
        let mut folders = thierry_folders();
        folders.push(child("F02E", "Ethias", "F02"));
        folders.push(folder("INBOX", "Boîte de réception", Some("inbox")));
        let messages = vec![mail("1", "INBOX", "a@b-corp.be", "x", "2026-12-01")];
        let rules = vec![Rule {
            sender: "@b-corp.be".to_owned(),
            target: Target::Folder("02 Assurances / Ethias".to_owned()),
        }];
        let plan = analyse(&messages, &folders, &rules, TODAY);
        assert_eq!(
            group(&plan, "@b-corp.be").destination,
            Some(Destination::Existing {
                id: "F02E".to_owned(),
                name: "02 Assurances / Ethias".to_owned(),
            })
        );
    }

    #[test]
    fn quarantine_is_never_offered_again() {
        let mut folders = thierry_folders();
        folders.push(folder("Q", "TriMail – Quarantaine", None));
        let rules = vec![Rule {
            sender: "@spam.be".to_owned(),
            target: Target::Trash,
        }];
        let messages = vec![
            mail("1", "Q", "x@spam.be", "a", "2026-12-01"),
            mail("2", "inbox", "x@spam.be", "b", "2026-12-01"),
        ];
        let plan = analyse(&messages, &folders, &rules, TODAY);
        let ids: Vec<&str> = group(&plan, "@spam.be")
            .cleanup
            .iter()
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(ids, vec!["2"]);
    }
}
