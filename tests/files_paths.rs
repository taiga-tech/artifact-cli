use artifact_cli::files::{validate_path, validate_set};

#[test]
fn normal_nested_and_japanese_paths_are_valid() {
    for path in [
        "index.html",
        "assets/site-1.css",
        "pages/説明.html",
        "assets/name with spaces.png",
    ] {
        assert!(validate_path(path).is_ok(), "{path:?}");
    }
}

#[test]
fn traversal_hidden_url_and_platform_ambiguous_paths_are_rejected() {
    for path in [
        "",
        "/index.html",
        "../index.html",
        "a/../index.html",
        "./index.html",
        "a//b.txt",
        "a/",
        "a\\b.txt",
        "C:/a.txt",
        "x%2fy.txt",
        "x?token.txt",
        "a#b.txt",
        "a;b.txt",
        ".env",
        "a/.git/config",
        "index.html\0",
        "a\u{2028}txt",
        "a\u{2029}txt",
        "a\u{202e}txt",
        "a\u{2066}txt",
        "CON",
        "con.txt",
        "AUX.png",
        "com1.js",
        "COM0.txt",
        "lpt0",
        "LPT¹.css",
        "dir/name.",
        "dir/name ",
        "dir/ name",
        "dir/one|two.js",
        "dir/*.js",
        "dir/<name>.js",
    ] {
        assert!(validate_path(path).is_err(), "{path:?}");
    }
    assert!(validate_path(&format!("{}.txt", "a".repeat(512))).is_err());
}

#[test]
fn complete_sets_require_index_and_reject_duplicates_or_prefix_collisions() {
    assert!(validate_set(["styles.css"]).is_err());
    assert!(validate_set(["Index.html"]).is_err());
    assert!(validate_set(["index.html", "index.html"]).is_err());
    assert!(validate_set(["index.html", "MAIN.js", "main.js"]).is_err());
    assert!(validate_set(["index.html", "assets", "assets/main.js"]).is_err());
    assert!(validate_set(["index.html", "Assets", "assets/main.js"]).is_err());
    assert!(validate_set(["index.html", "Assets/a.js", "assets/b.js"]).is_err());
    assert!(validate_set(["index.html", "assets/main.js", "assets/style.css"]).is_ok());
}

#[test]
fn sets_reject_names_that_differ_only_in_unicode_normalization() {
    // NFC "é" and NFD "e" + combining acute name one file on macOS.
    let (composed, decomposed) = ("caf\u{e9}", "cafe\u{301}");
    for set in [
        [format!("{composed}.txt"), format!("{decomposed}.txt")],
        [format!("{composed}/a.js"), format!("{decomposed}/b.js")],
        [composed.to_owned(), format!("{decomposed}/a.js")],
        [format!("{composed}.TXT"), format!("{decomposed}.txt")],
    ] {
        let paths = ["index.html", set[0].as_str(), set[1].as_str()];
        assert!(validate_set(paths).is_err(), "{set:?}");
    }
    assert!(validate_set(["index.html", "caf\u{e9}.txt", "cafe.txt"]).is_ok());
}
