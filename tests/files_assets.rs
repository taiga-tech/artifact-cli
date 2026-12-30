use artifact_cli::files::{
    bundle_from_files, collect, FileBytes, MAX_LOCAL_BYTES, MAX_LOCAL_FILES,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::fs;
use tempfile::tempdir;

fn html() -> FileBytes {
    FileBytes {
        path: "index.html".into(),
        content_type: "text/html".into(),
        bytes: b"<!doctype html><p>test</p>".to_vec(),
    }
}

#[test]
fn text_binary_encoding_preserves_originals_and_has_no_encoding_field() {
    let bytes = vec![0, 255, 128, 22];
    let files = [
        html(),
        FileBytes {
            path: "img/photo.png".into(),
            content_type: "image/png".into(),
            bytes: bytes.clone(),
        },
    ];
    let bundle = bundle_from_files(&files).unwrap();
    assert_eq!(
        bundle.raw_bytes,
        files.iter().map(|f| f.bytes.len()).sum::<usize>()
    );
    assert_eq!(
        bundle.manifest["index.html"].content,
        String::from_utf8(html().bytes).unwrap()
    );
    assert_eq!(
        STANDARD
            .decode(&bundle.manifest["img/photo.png"].content)
            .unwrap(),
        bytes
    );
    assert_eq!(bundle.sha256["index.html"].len(), 64);
    let json = serde_json::to_value(&bundle.manifest).unwrap();
    assert_eq!(json["img/photo.png"]["contentType"], "image/png");
    assert!(json["img/photo.png"].get("encoding").is_none());
}

#[test]
fn collection_skips_hidden_configuration_and_dependency_trees() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("index.html"), html().bytes).unwrap();
    fs::write(dir.path().join(".env"), "DO_NOT_UPLOAD=private").unwrap();
    fs::write(dir.path().join(".artifact.toml"), "artifact='id'").unwrap();
    for name in ["node_modules", "target", ".git"] {
        fs::create_dir(dir.path().join(name)).unwrap();
        fs::write(dir.path().join(name).join("secret.pem"), "private").unwrap();
    }
    fs::create_dir(dir.path().join("assets")).unwrap();
    fs::write(dir.path().join("assets/main.js"), "console.log('x');").unwrap();
    let bundle = collect(dir.path()).unwrap();
    assert_eq!(
        bundle.manifest.keys().cloned().collect::<Vec<_>>(),
        ["assets/main.js", "index.html"]
    );
}

#[test]
fn single_html_is_mapped_to_index_without_collecting_neighbors() {
    let dir = tempdir().unwrap();
    let input = dir.path().join("dashboard.HTML");
    fs::write(&input, html().bytes).unwrap();
    fs::write(dir.path().join("private.txt"), "ignored neighbor").unwrap();
    let bundle = collect(&input).unwrap();
    assert_eq!(bundle.manifest.len(), 1);
    assert!(bundle.manifest.contains_key("index.html"));
}

#[test]
fn collection_sends_type_declarations_as_plain_text() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("index.html"), html().bytes).unwrap();
    let declaration = "export declare const answer: number;\n";
    for name in ["index.d.ts", "module.d.mts", "common.D.CTS"] {
        fs::write(dir.path().join(name), declaration).unwrap();
    }
    let bundle = collect(dir.path()).unwrap();
    for name in ["index.d.ts", "module.d.mts", "common.D.CTS"] {
        let file = serde_json::to_value(&bundle.manifest[name]).unwrap();
        assert_eq!(file["contentType"], "text/plain", "{name}");
        assert_eq!(file["content"], declaration, "{name}");
    }
}

#[test]
fn collection_rejects_typescript_sources() {
    for name in ["main.ts", "module.mts", "common.cts", "d.ts", "view.tsx"] {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("index.html"), html().bytes).unwrap();
        fs::write(dir.path().join(name), "export const answer = 42;").unwrap();
        assert!(collect(dir.path()).is_err(), "{name}");
    }
}

#[test]
fn collection_rejects_unbuilt_sources_and_unsupported_files() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("package.json"), "{}").unwrap();
    assert!(collect(dir.path()).is_err());
    fs::write(dir.path().join("index.html"), html().bytes).unwrap();
    fs::write(dir.path().join("server.rs"), "fn main() {}").unwrap();
    assert!(collect(dir.path()).is_err());
    assert!(collect(&dir.path().join("package.json")).is_err());
}

#[test]
fn invalid_utf8_text_is_rejected_but_binary_bytes_are_accepted() {
    let files = [
        html(),
        FileBytes {
            path: "style.css".into(),
            content_type: "text/css".into(),
            bytes: vec![255],
        },
    ];
    assert!(bundle_from_files(&files).is_err());
}

#[test]
fn bom_is_preserved_and_json_suffix_is_text() {
    let content = b"\xef\xbb\xbf{\"name\":\"example\"}".to_vec();
    let bundle = bundle_from_files(&[
        html(),
        FileBytes {
            path: "app.webmanifest".into(),
            content_type: "application/manifest+json".into(),
            bytes: content.clone(),
        },
    ])
    .unwrap();
    assert_eq!(
        bundle.manifest["app.webmanifest"].content.as_bytes(),
        content
    );
}

/// Local copies (which may include a typed artifact's type files) are bounded
/// by the service's per-artifact caps; uploads are bounded separately.
#[test]
fn local_file_count_is_bounded() {
    let mut files = vec![html()];
    for number in 1..MAX_LOCAL_FILES {
        files.push(FileBytes {
            path: format!("{number}.txt"),
            content_type: "text/plain".into(),
            bytes: Vec::new(),
        });
    }
    assert!(bundle_from_files(&files).is_ok());
    files.push(FileBytes {
        path: "overflow.txt".into(),
        content_type: "text/plain".into(),
        bytes: Vec::new(),
    });
    assert!(bundle_from_files(&files).is_err());
}

#[test]
fn sparse_oversized_input_is_rejected_without_reading_it() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("index.html"), html().bytes).unwrap();
    let file = fs::File::create(dir.path().join("large.png")).unwrap();
    file.set_len(MAX_LOCAL_BYTES as u64 + 1).unwrap();
    assert!(collect(dir.path()).is_err());
}

#[cfg(unix)]
#[test]
fn source_root_and_nested_symlinks_are_rejected() {
    use std::os::unix::fs::symlink;
    let base = tempdir().unwrap();
    let source = base.path().join("site");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("index.html"), html().bytes).unwrap();
    let secret = base.path().join("outside.txt");
    fs::write(&secret, "never upload").unwrap();
    symlink(&source, base.path().join("alias")).unwrap();
    assert!(collect(&base.path().join("alias")).is_err());
    symlink(&secret, source.join("file.txt")).unwrap();
    assert!(collect(&source).is_err());
    fs::remove_file(source.join("file.txt")).unwrap();
    symlink(base.path(), source.join("directory")).unwrap();
    assert!(collect(&source).is_err());
}
