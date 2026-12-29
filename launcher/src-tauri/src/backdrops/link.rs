//! Pictures from the internet.

use std::sync::LazyLock;

use regex::Regex;

use super::SECONDS;
use crate::net;
use crate::text;
use crate::themes::LARGEST_IMAGE;
use crate::ui::Done;

/// The size the launcher asks Unsplash for: sharp on a 1440p window without a file of 20 MB.
const UNSPLASH: &str = "https://images.unsplash.com/";
const UNSPLASH_SIZE: &str = "?w=2560&q=85&fm=jpg";

/// How long all of a picture may take.
const WHOLE: u64 = 300;

pub fn download(url: &str) -> Done<Vec<u8>> {
    let most = LARGEST_IMAGE as u64;
    match net::get_bytes(url, SECONDS, WHOLE, most) {
        Ok(Some(bytes)) => Ok(bytes),
        Ok(None) => Err(text!("backdrops.large", &(most >> 20)).into()),
        Err(_) => Err(text!("backdrops.offline").into()),
    }
}

/// What a link leads to, with a name for it. A page about a picture, such as one of Unsplash, names the picture itself.
pub fn fetch(url: &str) -> Done<(String, Vec<u8>)> {
    if !net::is_allowed(url) {
        return Err(text!("backdrops.linkBad").into());
    }
    let url = sized(url);
    let bytes = download(&url)?;
    let page = pictured(&bytes).filter(|to| net::is_allowed(to));
    match page {
        Some(to) => Ok((name_of(&url), download(&sized(&to))?)),
        None => Ok((name_of(&url), bytes)),
    }
}

/// Unsplash's own address of a photograph gives the whole of it, and that of a page a small one with a mark on it.
fn sized(url: &str) -> String {
    match url.strip_prefix(UNSPLASH) {
        Some(rest) => {
            let photo = rest.split(['?', '#']).next().unwrap_or_default();
            format!("{UNSPLASH}{photo}{UNSPLASH_SIZE}")
        }
        None => url.to_owned(),
    }
}

/// The picture a page has for previews of itself.
fn pictured(bytes: &[u8]) -> Option<String> {
    static TAG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)<meta\s[^>]*["']og:image["'][^>]*>"#).unwrap());
    static CONTENT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)\scontent=["']([^"']+)["']"#).unwrap());
    let start = bytes.trim_ascii_start();
    if !start.starts_with(b"<") {
        return None;
    }
    let page = String::from_utf8_lossy(bytes);
    let tag = TAG.find(&page)?.as_str();
    Some(CONTENT.captures(tag)?[1].replace("&amp;", "&"))
}

/// The last part of the address, or the site when that says nothing.
fn name_of(url: &str) -> String {
    let plain = url.split(['?', '#']).next().unwrap_or_default();
    let (_, plain) = plain.split_once("://").unwrap_or_default();
    let (site, path) = plain.split_once('/').unwrap_or((plain, ""));
    let last = path.rsplit('/').next().unwrap_or_default();
    match last.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem.replace("%20", " "),
        _ => site.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_leads_to_its_picture_and_a_photograph_comes_in_a_fitting_size() {
        let page = br#"<!doctype html><meta name="x" content="no"><meta property="og:image" content="https://images.unsplash.com/photo-1?w=1200&amp;mark=x">"#;
        let picture = pictured(page).unwrap();
        assert_eq!(picture, "https://images.unsplash.com/photo-1?w=1200&mark=x");
        assert_eq!(
            sized(&picture),
            "https://images.unsplash.com/photo-1?w=2560&q=85&fm=jpg"
        );
        assert_eq!(
            sized("https://example.com/a.png?x=1"),
            "https://example.com/a.png?x=1"
        );
        let turned = br#"<html><META content='https://a.example/b.jpg' property='og:image'>"#;
        assert_eq!(pictured(turned).unwrap(), "https://a.example/b.jpg");
        assert_eq!(pictured(b"\xff\xd8\xff og:image"), None);
        assert_eq!(pictured(b"<html>"), None);
    }

    #[test]
    fn a_picture_is_named_after_its_file_or_its_site() {
        assert_eq!(name_of("https://a.example/x/My%20View.jpg?w=1"), "My View");
        assert_eq!(name_of("https://a.example/photo-12"), "a.example");
        assert_eq!(name_of("https://a.example"), "a.example");
    }
}
