use artifact_cli::error::Error;
use artifact_cli::files::{write_snapshot, write_snapshot_with, FileBytes};
use std::fs;
use tempfile::tempdir;

fn files() -> Vec<FileBytes> {
    vec![
        FileBytes {
            path: "index.html".into(),
            content_type: "text/html".into(),
            bytes: b"<p>site</p>".to_vec(),
        },
        FileBytes {
            path: "images/pixel.png".into(),
            content_type: "image/png".into(),
            bytes: vec![0, 255, 128],
        },
    ]
}

#[test]
fn snapshot_saves_original_bytes_and_project_metadata_together() {
    let base = tempdir().unwrap();
    let destination = base.path().join("site");
    write_snapshot_with(&destination, &files(), |stage| {
        fs::write(stage.join(".artifact.toml"), "version='v1'")?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        fs::read(destination.join("images/pixel.png")).unwrap(),
        [0, 255, 128]
    );
    assert_eq!(
        fs::read_to_string(destination.join(".artifact.toml")).unwrap(),
        "version='v1'"
    );
    assert_eq!(fs::read_dir(base.path()).unwrap().count(), 1);
}

#[test]
fn existing_directory_and_files_are_not_overwritten() {
    let base = tempdir().unwrap();
    let destination = base.path().join("site");
    fs::create_dir(&destination).unwrap();
    assert!(write_snapshot(&destination, &files()).is_err());
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
    fs::write(destination.join("index.html"), "existing").unwrap();
    assert!(write_snapshot(&destination, &files()).is_err());
    assert_eq!(
        fs::read_to_string(destination.join("index.html")).unwrap(),
        "existing"
    );
}

#[test]
fn destination_created_during_staging_is_preserved() {
    let base = tempdir().unwrap();
    let destination = base.path().join("site");
    let result = write_snapshot_with(&destination, &files(), |_| {
        fs::create_dir(&destination)?;
        Ok(())
    });
    assert!(result.is_err());
    assert!(destination.is_dir());
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
    assert_eq!(fs::read_dir(base.path()).unwrap().count(), 1);
}

#[test]
fn metadata_failure_and_invalid_paths_leave_no_partial_destination() {
    let base = tempdir().unwrap();
    let destination = base.path().join("site");
    let result = write_snapshot_with(&destination, &files(), |_| {
        Err(Error::Config("fixture failure".into()))
    });
    assert!(result.is_err());
    assert!(!destination.exists());
    assert_eq!(fs::read_dir(base.path()).unwrap().count(), 0);
    let mut unsafe_files = files();
    unsafe_files[1].path = "../outside.txt".into();
    assert!(write_snapshot(&destination, &unsafe_files).is_err());
    assert_eq!(fs::read_dir(base.path()).unwrap().count(), 0);
}

#[test]
fn missing_parent_is_not_created() {
    let base = tempdir().unwrap();
    assert!(write_snapshot(&base.path().join("missing/site"), &files()).is_err());
    assert!(!base.path().join("missing").exists());
}

#[cfg(unix)]
#[test]
fn dangling_symlink_destination_is_not_followed() {
    use std::os::unix::fs::symlink;
    let base = tempdir().unwrap();
    let destination = base.path().join("site");
    let target = base.path().join("other");
    symlink(&target, &destination).unwrap();
    assert!(write_snapshot(&destination, &files()).is_err());
    assert!(fs::symlink_metadata(destination)
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(!target.exists());
}
