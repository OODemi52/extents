use super::*;
use crate::core::sidecar::{load_sidecar, save_sidecar, sidecar_path_for_image};
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

fn with_photo(test: impl FnOnce(&str)) {
    static N: AtomicU64 = AtomicU64::new(1);
    let dir = std::env::temp_dir().join(format!(
        "extents-document-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&dir).unwrap();
    let path = dir.canonicalize().unwrap().join("frame.png");
    fs::write(&path, b"test photo").unwrap();
    test(path.to_str().unwrap());
    fs::remove_dir_all(dir).unwrap();
}

fn exposure(value: f32) -> EditRecipe {
    EditRecipe {
        exposure_ev: value,
        ..EditRecipe::default()
    }
}

#[test]
fn viewing_and_reverting_to_the_last_save_do_not_publish() {
    with_photo(|path| {
        let mut doc = Document::open(path.into(), 1).unwrap();
        assert!(doc.pending(1, 0).unwrap().is_none());
        doc.apply(1, 3, exposure(1.25)).unwrap();
        assert!(doc.apply(1, 2, exposure(-1.0)).is_err());
        doc.apply(1, 4, EditRecipe::default()).unwrap();
        assert!(doc.pending(1, 4).unwrap().is_none());
        assert!(!sidecar_path_for_image(path).unwrap().exists());
        assert_eq!(fs::read(path).unwrap(), b"test photo");
    })
}

#[test]
fn a_newer_edit_survives_a_late_success_and_saves_again() {
    with_photo(|path| {
        let mut doc = Document::open(path.into(), 2).unwrap();
        doc.apply(2, 1, exposure(0.25)).unwrap();
        let first = doc.pending(2, 1).unwrap().unwrap();
        doc.apply(2, 7, exposure(1.5)).unwrap();
        let revision = first.commit().unwrap();
        doc.complete(first, revision).unwrap();
        assert_eq!(load_sidecar(path).unwrap().recipe(), &exposure(0.25));
        assert!(doc.dirty());
        assert!(doc.pending(2, 1).is_err());
        let latest = doc.pending(2, 7).unwrap().unwrap();
        let revision = latest.commit().unwrap();
        doc.complete(latest, revision).unwrap();
        assert!(!doc.dirty());
        assert_eq!(load_sidecar(path).unwrap().recipe(), &exposure(1.5));
        assert_eq!(fs::read(path).unwrap(), b"test photo");
    });
}

#[test]
fn an_external_save_wins_and_the_unsaved_edit_is_retained() {
    with_photo(|path| {
        let mut doc = Document::open(path.into(), 12).unwrap();
        doc.apply(12, 1, exposure(1.5)).unwrap();
        let first = doc.pending(12, 1).unwrap().unwrap();
        let mut external = load_sidecar(path).unwrap();
        external.set_recipe(exposure(-0.5)).unwrap();
        save_sidecar(path, &external).unwrap();
        doc.apply(12, 2, exposure(2.0)).unwrap();
        assert!(first.commit().is_err());
        assert!(doc.pending(12, 2).unwrap().unwrap().commit().is_err());
        assert!(doc.dirty());
        assert_eq!(doc.live.recipe(), &exposure(2.0));
        assert_eq!(load_sidecar(path).unwrap().recipe(), &exposure(-0.5));
    });
}

#[test]
fn returning_to_the_same_photo_does_not_reuse_authority() {
    with_photo(|path| {
        let candidate = Document::open(path.into(), 0).unwrap();
        assert!(candidate.pending(0, 0).is_err());
        let mut first = Document::open(path.into(), 40).unwrap();
        first.apply(40, 2, exposure(0.5)).unwrap();
        let job = first.pending(40, 2).unwrap().unwrap();
        let receipt = job.commit().unwrap();
        let mut next = Document::open(path.into(), 42).unwrap();
        assert!(next.apply(40, 3, exposure(1.0)).is_err());
        assert!(next.pending(40, 2).is_err());
        assert!(next.complete(job, receipt).is_err());
        assert!(!next.dirty());
        assert_eq!(next.live.recipe(), &exposure(0.5));
    });
}

#[test]
fn replacing_the_image_or_an_invalid_recipe_cannot_overwrite_a_file() {
    with_photo(|path| {
        let mut doc = Document::open(path.into(), 3).unwrap();
        assert!(doc.apply(3, 1, exposure(f32::NAN)).is_err());
        assert!(doc.apply(3, 1, exposure(6.0)).is_err());
        assert_eq!(doc.serial, 0);
        doc.apply(3, 1, exposure(0.25)).unwrap();
        fs::write(path, b"another photo").unwrap();
        assert!(doc.unchanged().is_err());
        assert!(doc.pending(3, 1).unwrap().unwrap().commit().is_err());
        assert!(!sidecar_path_for_image(path).unwrap().exists());
        assert_eq!(fs::read(path).unwrap(), b"another photo");
    });
}

#[test]
fn a_pending_save_cannot_follow_a_byte_identical_replacement() {
    with_photo(|path| {
        let mut doc = Document::open(path.into(), 8).unwrap();
        doc.apply(8, 1, exposure(1.0)).unwrap();
        let pending = doc.pending(8, 1).unwrap().unwrap();
        let replacement = Path::new(path).with_file_name("other.png");
        fs::write(&replacement, fs::read(path).unwrap()).unwrap();
        fs::rename(replacement, path).unwrap();
        assert!(pending.commit().is_err());
        assert!(doc.dirty());
        assert!(!sidecar_path_for_image(path).unwrap().exists());
    });
}

#[test]
fn even_an_equal_token_and_revision_do_not_authorize_a_different_open() {
    with_photo(|path| {
        let mut first = Document::open(path.into(), 8).unwrap();
        let mut next = Document::open(path.into(), 8).unwrap();
        first.apply(8, 1, exposure(1.0)).unwrap();
        next.apply(8, 1, exposure(-1.0)).unwrap();
        let pending = first.pending(8, 1).unwrap().unwrap();
        let receipt = pending.commit().unwrap();
        assert!(next.complete(pending, receipt).is_err());
        assert!(next.dirty());
        assert_eq!(next.live.recipe(), &exposure(-1.0));
        assert!(next.pending(8, 1).unwrap().unwrap().commit().is_err());
        assert_eq!(load_sidecar(path).unwrap().recipe(), &exposure(1.0));
    });
}

#[test]
fn publication_rechecks_the_locked_photo_after_the_early_identity_check() {
    with_photo(|path| {
        let mut doc = Document::open(path.into(), 29).unwrap();
        doc.apply(29, 1, exposure(1.5)).unwrap();
        let pending = doc.pending(29, 1).unwrap().unwrap();
        pending.source.check().unwrap();
        let other = Path::new(path).with_file_name("replacement.png");
        fs::copy(path, &other).unwrap();
        fs::rename(other, path).unwrap();

        // Enter the writer directly, past the document's early check.
        assert!(pending.source.save_edits(&pending.snapshot).is_err());
        assert!(!sidecar_path_for_image(path).unwrap().exists());
        assert_eq!(
            fs::read_dir(Path::new(path).parent().unwrap())
                .unwrap()
                .count(),
            1
        );
    });
}
