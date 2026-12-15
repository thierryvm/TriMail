//! A mail as Thierry reads it inside TriMail, with its layout but made
//! harmless (ADR 0015).
//!
//! The HTML that Outlook stores is cleaned by `ammonia` with a short allow
//! list: no script, no form, no `<style>` block, no link that can be
//! followed and no picture fetched from the internet. Only pictures
//! already inside the mail (`data:image/...`) are kept. The web view adds
//! two more walls on top: a sandboxed frame with no script, and a content
//! policy that forbids every network load.

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// What the cleaning removed, so the app can say it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct Blocked {
    /// Pictures that would have been fetched (remote or `cid:`).
    pub images: usize,
    /// Links turned into plain text.
    pub links: usize,
}

/// Picture formats kept when they are already inside the mail. SVG is left
/// out: it can carry script.
const INLINE_PICTURES: [&str; 5] = [
    "data:image/png;",
    "data:image/jpeg;",
    "data:image/jpg;",
    "data:image/gif;",
    "data:image/webp;",
];

/// CSS that could load something or run something.
const RISKY_CSS: [&str; 7] = [
    "url(",
    "image-set(",
    "expression",
    "@import",
    "javascript:",
    "behavior",
    "-moz-binding",
];

/// Attributes that hold an address the web view could follow.
const URL_ATTRIBUTES: [&str; 8] = [
    "href",
    "src",
    "srcset",
    "cite",
    "background",
    "action",
    "poster",
    "longdesc",
];

/// Cleans one mail body that Outlook stores as HTML.
#[must_use]
pub fn clean_html(html: &str) -> (String, Blocked) {
    let images = Arc::new(AtomicUsize::new(0));
    let links = Arc::new(AtomicUsize::new(0));
    let (img_count, link_count) = (Arc::clone(&images), Arc::clone(&links));
    let cleaned = ammonia::Builder::default()
        .add_tags(&["font", "center"])
        .add_generic_attributes(&[
            "style",
            "align",
            "valign",
            "width",
            "height",
            "bgcolor",
            "color",
            "face",
            "size",
            "dir",
            "border",
            "cellpadding",
            "cellspacing",
        ])
        .add_url_schemes(&["data", "cid"])
        .link_rel(None)
        .attribute_filter(move |element, attribute, value| {
            if element == "img" && attribute == "src" {
                if is_inline_picture(value) {
                    return Some(Cow::Borrowed(value));
                }
                img_count.fetch_add(1, Ordering::Relaxed);
                return None;
            }
            if element == "a" && attribute == "href" {
                link_count.fetch_add(1, Ordering::Relaxed);
                return None;
            }
            if URL_ATTRIBUTES.contains(&attribute) {
                return None;
            }
            if attribute == "style" {
                return safe_style(value).map(Cow::Owned);
            }
            Some(Cow::Borrowed(value))
        })
        .clean(html)
        .to_string();
    let blocked = Blocked {
        images: images.load(Ordering::Relaxed),
        links: links.load(Ordering::Relaxed),
    };
    (cleaned, blocked)
}

/// Turns a plain-text body into HTML that keeps its line breaks.
#[must_use]
pub fn text_as_html(text: &str) -> String {
    format!(
        r#"<pre style="white-space: pre-wrap; font-family: inherit; margin: 0">{}</pre>"#,
        ammonia::clean_text(text)
    )
}

fn is_inline_picture(src: &str) -> bool {
    let lower = src.trim_start().to_ascii_lowercase();
    INLINE_PICTURES.iter().any(|p| lower.starts_with(p)) && lower.contains(";base64,")
}

/// Keeps the declarations of a `style` attribute that cannot load anything.
fn safe_style(value: &str) -> Option<String> {
    let kept: Vec<&str> = value
        .split(';')
        .map(str::trim)
        .filter(|decl| !decl.is_empty())
        .filter(|decl| {
            let lower = decl.to_ascii_lowercase().replace(['\\', ' '], "");
            !RISKY_CSS.iter().any(|bad| lower.contains(bad))
        })
        .collect();
    (!kept.is_empty()).then(|| kept.join("; "))
}

/// Outlook on the web hosts that may be opened from a mail's `webLink`.
const OUTLOOK_HOSTS: [&str; 3] = [
    "https://outlook.live.com/",
    "https://outlook.office.com/",
    "https://outlook.office365.com/",
];

/// True when `url` opens Outlook on the web and nothing else.
#[must_use]
pub fn is_outlook_link(url: &str) -> bool {
    url.len() <= 4096
        && OUTLOOK_HOSTS.iter().any(|host| url.starts_with(host))
        && !url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"')
}

/// The set of hosts, for the ADR and tests.
#[must_use]
pub fn outlook_hosts() -> HashSet<&'static str> {
    OUTLOOK_HOSTS.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_and_handlers_disappear() {
        let (out, _) = clean_html(
            r#"<p onclick="steal()">Bonjour</p><script>alert(1)</script><iframe src="https://x.example"></iframe>"#,
        );
        assert_eq!(out, "<p>Bonjour</p>");
    }

    #[test]
    fn remote_pictures_are_blocked_and_counted() {
        let (out, blocked) = clean_html(
            r#"<img src="https://track.example/pixel.gif" alt="pixel"><img src="cid:logo@x"><img src="data:image/png;base64,iVBOR">"#,
        );
        assert!(!out.contains("track.example"));
        assert!(!out.contains("cid:"));
        assert!(out.contains("data:image/png;base64,iVBOR"));
        assert_eq!(blocked.images, 2);
    }

    #[test]
    fn svg_data_is_not_a_safe_picture() {
        let (out, blocked) = clean_html(r#"<img src="data:image/svg+xml;base64,PHN2Zz4=">"#);
        assert!(!out.contains("svg"));
        assert_eq!(blocked.images, 1);
    }

    #[test]
    fn links_become_text() {
        let (out, blocked) = clean_html(
            r#"<a href="https://faux-paypal.example/login" target="_blank">Connexion</a>"#,
        );
        assert_eq!(out, "<a>Connexion</a>");
        assert_eq!(blocked.links, 1);
    }

    #[test]
    fn css_that_loads_is_dropped_the_rest_stays() {
        let (out, _) = clean_html(
            r##"<div style="color: red; background: URL(https://x.example/a.png); font-weight: bold" bgcolor="#fff">x</div>"##,
        );
        assert!(out.contains("color: red; font-weight: bold"));
        assert!(!out.to_ascii_lowercase().contains("url("));
        let (out, _) = clean_html(r#"<div style="background:u\rl(https://x.example)">x</div>"#);
        assert_eq!(out, "<div>x</div>");
    }

    #[test]
    fn style_blocks_and_forms_are_removed() {
        let (out, _) = clean_html(
            r#"<style>@import url(https://x.example/a.css);</style><form action="https://x.example"><input name="pw"></form>ok"#,
        );
        assert_eq!(out, "ok");
    }

    #[test]
    fn layout_attributes_survive() {
        let (out, _) = clean_html(
            r##"<table width="600" cellpadding="0" align="center"><tr><td valign="top"><font color="#333" face="Arial">Texte</font></td></tr></table>"##,
        );
        assert!(out.contains(r#"width="600""#));
        assert!(out.contains(r#"valign="top""#));
        assert!(out.contains(r##"<font color="#333" face="Arial">"##));
    }

    #[test]
    fn plain_text_is_escaped() {
        let html = text_as_html("a < b\n<script>x</script>");
        assert!(!html.contains("<script>"));
        assert!(html.starts_with("<pre"));
    }

    #[test]
    fn only_outlook_links_open() {
        assert!(is_outlook_link(
            "https://outlook.live.com/owa/?ItemID=AQMk%2F&exvsurl=1&viewmodel=ReadMessageItem"
        ));
        assert!(!is_outlook_link("https://outlook.live.com.evil.example/"));
        assert!(!is_outlook_link("http://outlook.live.com/owa/"));
        assert!(!is_outlook_link("file:///C:/Windows/System32/calc.exe"));
        assert!(!is_outlook_link("https://outlook.live.com/a b"));
        assert_eq!(outlook_hosts().len(), 3);
    }
}
