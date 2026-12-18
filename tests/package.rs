//! Guards what crates.io renders and accepts: the README is read away from the repository, so its
//! links must be absolute, and the manifest must be publishable.

use std::fs;

fn readme() -> String {
    fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/README.md")).unwrap()
}

fn manifest() -> String {
    fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap()
}

#[test]
fn readme_has_no_relative_links() {
    let readme = readme();
    let mut rest = readme.as_str();
    let mut checked = 0;

    while let Some(at) = rest.find("](") {
        rest = &rest[at + 2..];
        let target = &rest[..rest.find(')').expect("unclosed link")];
        assert!(
            target.starts_with("https://") || target.starts_with('#'),
            "relative README link: {target}"
        );
        checked += 1;
    }

    assert!(checked > 0);
}

#[test]
fn readme_links_the_notifications_guide() {
    assert!(readme().contains("docs/notifications.md"));
    assert!(!readme().contains("laravel-telegram"));
}

#[test]
fn manifest_is_publishable() {
    let manifest = manifest();

    assert!(manifest.contains(r#"repository = "https://github.com/DavePodosyan/telegram-laravel-rust""#));
    assert!(!manifest.contains("publish = false"));
    assert!(manifest.contains(r#"keywords = ["telegram", "bot", "laravel", "telegram-bot", "webhook"]"#));
    assert!(manifest.contains(r#"categories = ["api-bindings", "web-programming"]"#));
}
