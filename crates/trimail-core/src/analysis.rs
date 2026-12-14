//! The analysis: reads the whole cached mailbox and proposes a tidy-up plan.
//!
//! This is the "expert who does the work": it groups the mail by sender,
//! sorts each sender into a category (bank, bills, orders...), and proposes
//! a folder per category and the moves that fill it. Nothing here touches
//! the mailbox: the plan is only a proposal that Thierry reviews, corrects
//! and applies (ADR 0012).
//!
//! Safety rules, hard-coded on purpose:
//! - people Thierry writes to stay in the inbox;
//! - flagged mail never moves;
//! - recent unread mail from a person stays in the inbox;
//! - the plan never deletes: old promotions are only *offered* for
//!   Deleted Items, off by default, in a separate list.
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
    /// People Thierry writes to: always kept in the inbox.
    People,
    /// Banks, payments, insurance.
    Bank,
    /// Bills, subscriptions, utilities.
    Bills,
    /// Public services, health insurance, taxes.
    Admin,
    /// Orders and deliveries.
    Orders,
    /// Trips and bookings.
    Travel,
    /// Social networks.
    Social,
    /// Account notifications, security codes, services.
    Notifications,
    /// Newsletters and promotions.
    Newsletters,
    /// Nothing recognised: left where it is.
    Unsorted,
}

impl Category {
    /// Every category, in display order.
    pub const ALL: [Self; 10] = [
        Self::People,
        Self::Bank,
        Self::Bills,
        Self::Admin,
        Self::Orders,
        Self::Travel,
        Self::Social,
        Self::Notifications,
        Self::Newsletters,
        Self::Unsorted,
    ];

    /// Name of the proposed folder, or `None` when the mail stays put.
    #[must_use]
    pub fn folder_name(self) -> Option<&'static str> {
        match self {
            Self::People | Self::Unsorted => None,
            Self::Bank => Some("Banque & assurances"),
            Self::Bills => Some("Factures & abonnements"),
            Self::Admin => Some("Administration"),
            Self::Orders => Some("Achats & livraisons"),
            Self::Travel => Some("Voyages"),
            Self::Social => Some("Réseaux sociaux"),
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

    /// Lower-case words that, found in an existing folder name, mean that
    /// folder already plays this role.
    fn folder_hints(self) -> &'static [&'static str] {
        match self {
            Self::People | Self::Unsorted => &[],
            Self::Bank => &["banque", "bank", "assurance"],
            Self::Bills => &["facture", "invoice", "abonnement"],
            Self::Admin => &["administration", "admin", "impot", "mutuelle", "mutualite"],
            Self::Orders => &["achat", "commande", "livraison", "shopping"],
            Self::Travel => &["voyage", "travel", "vacance"],
            Self::Social => &["reseaux", "social"],
            Self::Notifications => &["notification"],
            Self::Newsletters => &["newsletter", "promo", "pub"],
        }
    }

    /// Sender domains (or domain fragments) that mean this category.
    fn domains(self) -> &'static [&'static str] {
        match self {
            Self::Bank => &[
                "bnpparibasfortis",
                "fortis",
                "belfius",
                "ing.be",
                "ing.com",
                "kbc",
                "cbc.be",
                "argenta",
                "crelan",
                "keytrade",
                "beobank",
                "fintro",
                "hellobank",
                "bpost.be",
                "paypal",
                "revolut",
                "wise.com",
                "n26",
                "visa",
                "mastercard",
                "axa",
                "ethias",
                "ag.be",
                "aginsurance",
                "allianz",
                "baloise",
                "dkv",
            ],
            Self::Bills => &[
                "proximus",
                "orange.be",
                "telenet",
                "voo.be",
                "engie",
                "luminus",
                "totalenergies",
                "mega.be",
                "eneco",
                "scarlet",
                "base.be",
                "edpnet",
                "netflix",
                "spotify",
                "disneyplus",
                "deezer",
                "swde",
                "cile.be",
            ],
            Self::Admin => &[
                "belgium.be",
                "fgov.be",
                "minfin",
                "myminfin",
                "ebox",
                "itsme",
                "mutualite",
                "solidaris",
                "partenamut",
                "mc.be",
                "helan",
                "onem",
                "inami",
                "wallonie.be",
                "commune",
                "socialsecurity",
                "mypension",
                "service-public",
                "gouv",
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
                "colissimo",
                "mondialrelay",
                "cdiscount",
                "lidl",
                "aldi",
                "colruyt",
            ],
            Self::Travel => &[
                "booking.com",
                "airbnb",
                "expedia",
                "ryanair",
                "brusselsairlines",
                "tuifly",
                "tui.",
                "easyjet",
                "transavia",
                "sncb",
                "belgiantrain",
                "eurostar",
                "thalys",
                "flixbus",
                "trivago",
                "hotels.com",
                "accor",
                "europcar",
                "sixt",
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
                "discord",
                "youtube",
                "whatsapp",
                "messenger",
                "tumblr",
                "mastodon",
                "bsky",
                "threads.net",
            ],
            Self::Notifications => &[
                "github.com",
                "gitlab",
                "google.com",
                "accounts.google",
                "microsoft.com",
                "live.com",
                "apple.com",
                "icloud.com",
                "dropbox",
                "vercel",
                "supabase",
                "anthropic",
                "openai",
                "notion",
                "slack",
                "zoom.us",
                "adobe",
                "steampowered",
                "epicgames",
                "playstation",
                "xbox",
                "nintendo",
            ],
            Self::People | Self::Newsletters | Self::Unsorted => &[],
        }
    }

    /// Words of a subject line that mean this category.
    fn subject_words(self) -> &'static [&'static str] {
        match self {
            Self::Bank => &["extrait de compte", "virement", "domiciliation", "relevé"],
            Self::Bills => &[
                "facture",
                "invoice",
                "votre abonnement",
                "reçu de paiement",
                "receipt",
            ],
            Self::Admin => &["avertissement-extrait de rôle", "déclaration", "impôt"],
            Self::Orders => &[
                "votre commande",
                "your order",
                "commande n",
                "livraison",
                "expédié",
                "shipped",
                "colis",
                "suivi de",
            ],
            Self::Travel => &[
                "réservation",
                "booking confirmation",
                "carte d'embarquement",
                "e-ticket",
            ],
            Self::Notifications => &[
                "code de vérification",
                "verification code",
                "connexion",
                "sign-in",
                "sécurité",
                "security alert",
                "mot de passe",
                "password",
            ],
            Self::Newsletters => &[
                "newsletter",
                "promo",
                "soldes",
                "% de réduction",
                "offre",
                "black friday",
                "unsubscribe",
                "désabonner",
            ],
            Self::People | Self::Social | Self::Unsorted => &[],
        }
    }
}

/// Where a rule sends a sender's mail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Target {
    /// Keep the mail where it is (usually the inbox).
    Keep,
    /// File it in a category's folder.
    Category(Category),
    /// File it in a folder Thierry names (created when missing).
    Folder(String),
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
    /// Whether this rule covers `address` (case-insensitive).
    #[must_use]
    pub fn matches(&self, address: &str) -> bool {
        let address = address.to_lowercase();
        let pattern = self.sender.trim().to_lowercase();
        if let Some(domain) = pattern.strip_prefix('@') {
            address
                .rsplit_once('@')
                .is_some_and(|(_, d)| d == domain || d.ends_with(&format!(".{domain}")))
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

/// All the mail of one sender, as the plan sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SenderGroup {
    /// Sender address, lower case.
    pub address: String,
    /// Display name, when known.
    pub name: Option<String>,
    /// Category chosen.
    pub category: Category,
    /// Why, in French, shown to Thierry.
    pub reason: String,
    /// The category comes from one of Thierry's rules.
    pub from_rule: bool,
    /// Messages from this sender, every folder included.
    pub total: usize,
    /// Unread messages.
    pub unread: usize,
    /// Most recent `receivedDateTime`.
    pub last_received: Option<String>,
    /// Where its movable mail goes, `None` when it stays put.
    pub destination: Option<Destination>,
    /// Ids of the messages the plan moves.
    pub moves: Vec<PlannedMove>,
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
    /// Senders, biggest first.
    pub groups: Vec<SenderGroup>,
    /// Messages moved in total.
    pub move_count: usize,
    /// Messages per category, every folder included.
    pub by_category: Vec<(Category, usize)>,
    /// Old promotions that *could* go to Deleted Items: never applied
    /// unless Thierry ticks them himself.
    pub optional_cleanup: Vec<PlannedMove>,
}

/// Mail received before this many days counts as old for the optional
/// clean-up of promotions.
pub const OLD_PROMO_DAYS: i64 = 365;

/// Unread mail from a person stays in the inbox for this many days.
pub const RECENT_DAYS: i64 = 30;

/// Folders whose mail the plan may move: the inbox and the archive. Mail
/// Thierry already filed elsewhere is his choice and stays.
const MOVABLE: [&str; 2] = ["inbox", "archive"];

fn domain_of(address: &str) -> &str {
    address.rsplit_once('@').map_or("", |(_, d)| d)
}

fn local_of(address: &str) -> &str {
    address.rsplit_once('@').map_or(address, |(l, _)| l)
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

/// Guesses the category of one sender from its address, name and subjects.
fn guess(address: &str, subjects: &[&str], mostly_other: bool) -> (Category, String) {
    let domain = domain_of(address);
    for category in Category::ALL {
        if let Some(hit) = category.domains().iter().find(|d| domain.contains(*d)) {
            return (category, format!("expéditeur reconnu ({hit})"));
        }
    }
    let folded: Vec<String> = subjects.iter().map(|s| fold(s)).collect();
    let mut best: Option<(Category, usize)> = None;
    for category in Category::ALL {
        let words = category.subject_words();
        let hits = folded
            .iter()
            .filter(|s| words.iter().any(|w| s.contains(&fold(w))))
            .count();
        if hits * 2 > folded.len() && best.is_none_or(|(_, b)| hits > b) {
            best = Some((category, hits));
        }
    }
    if let Some((category, _)) = best {
        return (category, "objet des messages".to_owned());
    }
    let local = local_of(address);
    let bulk = [
        "newsletter",
        "news",
        "promo",
        "marketing",
        "offre",
        "info",
        "hello",
        "deals",
    ];
    if bulk.iter().any(|w| local.contains(w)) {
        return (Category::Newsletters, "adresse d'envoi en masse".to_owned());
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
    if robot.iter().any(|w| local.contains(w)) {
        if mostly_other {
            return (
                Category::Newsletters,
                "envoi automatique classé « Autres » par Outlook".to_owned(),
            );
        }
        return (Category::Notifications, "envoi automatique".to_owned());
    }
    if mostly_other {
        return (
            Category::Newsletters,
            "classé « Autres » par Outlook".to_owned(),
        );
    }
    (
        Category::Unsorted,
        "rien de reconnu : laissé en place".to_owned(),
    )
}

/// Finds an existing top-level folder that already plays the role of
/// `category`, so the plan builds on Thierry's structure.
fn existing_folder(folders: &[MailFolder], name: &str, hints: &[&str]) -> Option<MailFolder> {
    let wanted = fold(name);
    folders
        .iter()
        .find(|f| f.well_known.is_none() && fold(&f.name) == wanted)
        .or_else(|| {
            folders.iter().find(|f| {
                let folded = fold(&f.name);
                f.well_known.is_none() && hints.iter().any(|h| folded.contains(h))
            })
        })
        .cloned()
}

/// Builds the plan.
///
/// `messages` is every cached message, `folders` the mailbox tree, `rules`
/// Thierry's corrections and `today` an ISO date (`2026-12-14`).
#[must_use]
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
    // A message synced from a well-known folder carries its name; one moved
    // by TriMail carries the folder id. Both are mapped to the name.
    let role = |folder_id: &str| -> String {
        well_known
            .get(folder_id)
            .map_or_else(|| folder_id.to_owned(), |w| (*w).to_owned())
    };

    let people: HashSet<String> = messages
        .iter()
        .filter(|m| role(&m.folder_id) == "sentitems")
        .flat_map(|m| m.to.iter().map(|a| a.to_lowercase()))
        .collect();

    let mut by_sender: BTreeMap<String, Vec<&MessageMeta>> = BTreeMap::new();
    for message in messages {
        let Some(from) = &message.from else { continue };
        let role = role(&message.folder_id);
        if matches!(role.as_str(), "sentitems" | "drafts") {
            continue;
        }
        by_sender
            .entry(from.to_lowercase())
            .or_default()
            .push(message);
    }

    let mut destinations: HashMap<String, Destination> = HashMap::new();
    let mut destination_for = |name: &str, hints: &[&str]| -> Destination {
        destinations
            .entry(fold(name))
            .or_insert_with(|| match existing_folder(folders, name, hints) {
                Some(found) => Destination::Existing {
                    id: found.id,
                    name: found.name,
                },
                None => Destination::New {
                    name: name.to_owned(),
                },
            })
            .clone()
    };

    let mut groups = Vec::new();
    let mut counts: BTreeMap<Category, usize> = BTreeMap::new();
    let mut optional_cleanup = Vec::new();
    for (address, mail) in by_sender {
        let rule = rules.iter().rev().find(|r| r.matches(&address));
        let subjects: Vec<&str> = mail.iter().filter_map(|m| m.subject.as_deref()).collect();
        let mostly_other = mail.iter().filter(|m| m.other).count() * 2 > mail.len();
        let (category, reason, target_name, from_rule) = match rule.map(|r| &r.target) {
            Some(Target::Keep) => (Category::People, "ta règle : garder".to_owned(), None, true),
            Some(Target::Category(c)) => (
                *c,
                "ta règle".to_owned(),
                c.folder_name().map(str::to_owned),
                true,
            ),
            Some(Target::Folder(name)) => (
                Category::Unsorted,
                "ta règle".to_owned(),
                Some(name.clone()),
                true,
            ),
            None if people.contains(&address) => (
                Category::People,
                "tu lui écris : reste dans la boîte de réception".to_owned(),
                None,
                false,
            ),
            None => {
                let (c, why) = guess(&address, &subjects, mostly_other);
                (c, why, c.folder_name().map(str::to_owned), false)
            }
        };
        *counts.entry(category).or_default() += mail.len();
        let destination = target_name.map(|name| {
            let hints = if from_rule && matches!(rule.map(|r| &r.target), Some(Target::Folder(_))) {
                &[][..]
            } else {
                category.folder_hints()
            };
            destination_for(&name, hints)
        });

        let mut moves = Vec::new();
        if let Some(dest) = &destination {
            for m in &mail {
                let here = role(&m.folder_id);
                let already = match dest {
                    Destination::Existing { id, .. } => &m.folder_id == id,
                    Destination::New { .. } => false,
                };
                let recent = m
                    .received
                    .as_deref()
                    .and_then(day_number)
                    .is_some_and(|d| today - d <= RECENT_DAYS);
                let keep = m.flagged
                    || already
                    || !MOVABLE.contains(&here.as_str())
                    || (!m.is_read && recent && category == Category::People);
                if !keep {
                    moves.push(PlannedMove {
                        id: m.id.clone(),
                        from_folder: m.folder_id.clone(),
                    });
                }
            }
        }
        if category == Category::Newsletters && !from_rule {
            for m in &mail {
                let old = m
                    .received
                    .as_deref()
                    .and_then(day_number)
                    .is_some_and(|d| today - d > OLD_PROMO_DAYS);
                if old && !m.flagged && role(&m.folder_id) != "deleteditems" {
                    optional_cleanup.push(PlannedMove {
                        id: m.id.clone(),
                        from_folder: m.folder_id.clone(),
                    });
                }
            }
        }
        groups.push(SenderGroup {
            name: mail.iter().find_map(|m| m.from_name.clone()),
            category,
            reason,
            from_rule,
            total: mail.len(),
            unread: mail.iter().filter(|m| !m.is_read).count(),
            last_received: mail.iter().filter_map(|m| m.received.clone()).max(),
            destination,
            moves,
            address,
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
        groups,
        optional_cleanup,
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
    fn known_senders_get_a_new_folder() {
        let messages = vec![
            mail(
                "1",
                "inbox",
                "info@amazon.com.be",
                "Votre commande",
                "2026-12-01",
            ),
            mail("2", "inbox", "info@amazon.com.be", "Expédié", "2026-12-02"),
        ];
        let plan = analyse(&messages, &[], &[], TODAY);
        assert_eq!(plan.new_folders, vec!["Achats & livraisons".to_owned()]);
        assert_eq!(plan.move_count, 2);
        assert_eq!(plan.groups[0].category, Category::Orders);
    }

    #[test]
    fn existing_folder_is_reused() {
        let folders = vec![folder("F1", "Ma banque", None)];
        let messages = vec![mail("1", "inbox", "x@belfius.be", "Extrait", "2026-12-01")];
        let plan = analyse(&messages, &folders, &[], TODAY);
        assert!(plan.new_folders.is_empty());
        assert_eq!(
            plan.groups[0].destination,
            Some(Destination::Existing {
                id: "F1".to_owned(),
                name: "Ma banque".to_owned()
            })
        );
    }

    #[test]
    fn people_flags_and_filed_mail_stay() {
        let mut sent = mail("s", "sentitems", "me@hotmail.com", "Salut", "2026-12-01");
        sent.to = vec!["Ami@Example.com".to_owned()];
        let mut flagged = mail("2", "inbox", "x@amazon.fr", "Commande", "2026-12-01");
        flagged.flagged = true;
        let messages = vec![
            sent,
            mail("1", "inbox", "ami@example.com", "Coucou", "2026-12-01"),
            flagged,
            mail("3", "F9", "x@amazon.fr", "Commande", "2026-12-01"),
        ];
        let plan = analyse(&messages, &[folder("F9", "Perso", None)], &[], TODAY);
        let friend = plan.groups.iter().find(|g| g.address == "ami@example.com");
        assert_eq!(friend.map(|g| g.category), Some(Category::People));
        assert_eq!(plan.move_count, 0);
    }

    #[test]
    fn rules_win_and_folder_rules_name_the_folder() {
        let messages = vec![
            mail("1", "inbox", "promo@shop.be", "Soldes", "2026-12-01"),
            mail("2", "inbox", "boss@work.be", "Planning", "2026-12-01"),
        ];
        let rules = vec![
            Rule {
                sender: "@shop.be".to_owned(),
                target: Target::Keep,
            },
            Rule {
                sender: "boss@work.be".to_owned(),
                target: Target::Folder("Travail".to_owned()),
            },
        ];
        let plan = analyse(&messages, &[], &rules, TODAY);
        assert_eq!(plan.new_folders, vec!["Travail".to_owned()]);
        assert_eq!(plan.move_count, 1);
        assert!(plan.groups.iter().all(|g| g.from_rule));
    }

    #[test]
    fn old_promotions_are_only_offered() {
        let mut old = mail("1", "inbox", "newsletter@brand.com", "Soldes", "2024-01-01");
        old.other = true;
        let plan = analyse(&[old], &[], &[], TODAY);
        assert_eq!(plan.groups[0].category, Category::Newsletters);
        assert_eq!(plan.optional_cleanup.len(), 1);
        // The plan itself only files it: nothing goes to the bin unasked.
        assert_eq!(
            plan.groups[0].destination.as_ref().map(Destination::name),
            Some("Newsletters & promos")
        );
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
}
