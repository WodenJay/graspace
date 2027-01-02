//! Decides what happens to a file's edits when it is typed in, saved or changed on disk.
use gpui_kit::SharedString;
use gsp_core::{Document, FileContent, Revision, Save};
use std::{io, sync::Arc};

#[derive(Default)]
pub(super) struct Edits {
    /// The version on disk that the edits are based on. None can't be edited.
    original: Option<Arc<Document>>,
    baseline: SharedString,
    dirty: bool,
    /// The edits come from an earlier run, which could have guessed the encoding.
    restored: bool,
    guessed: bool,
    changed: bool,
    missing: bool,
    saving: Option<Intent>,
    /// A save asked for while the file was busy.
    owed: Option<Intent>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Intent {
    Automatic,
    Manual {
        overwrite: Option<Revision>,
        close: bool,
    },
}

/// What keeps a save from starting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hold {
    None,
    /// The file is being renamed or deleted. A save to its old path would recreate it.
    Moving,
    /// A dialog or an unfinished composition.
    Input,
}

#[derive(Debug, PartialEq)]
pub(super) enum Start {
    Write {
        original: Arc<Document>,
        expected: Revision,
    },
    /// Nothing will announce that the hold ended.
    Retry,
    /// The file's encoding is not certain enough to write it.
    Refuse,
    Nothing,
}

#[derive(Debug)]
pub(super) enum Finish {
    Saved,
    Close,
    /// The next read shows the conflict.
    Changed,
    Ask {
        actual: Revision,
        close: bool,
    },
    Failed(io::Error),
}

#[derive(Debug, PartialEq)]
pub(super) enum Shown {
    Text(String),
    Image(Vec<u8>),
    Message(&'static str),
}

impl Edits {
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// The edits no longer match the version they are based on.
    pub fn conflict(&self) -> bool {
        self.dirty && self.changed
    }

    pub fn missing(&self) -> bool {
        self.missing
    }

    pub fn saving(&self) -> bool {
        self.saving.is_some()
    }

    pub fn editable(&self) -> bool {
        self.original.is_some()
    }

    /// Whether a later automatic save could have something to do.
    pub fn unsaved(&self) -> bool {
        self.dirty || self.saving()
    }

    /// The version that an unsaved draft is based on.
    pub fn draft(&self) -> Option<&Document> {
        self.original.as_deref().filter(|_| self.dirty)
    }

    pub fn restore(&mut self, original: Document) {
        self.baseline = original.normalized().into();
        self.original = Some(Arc::new(original));
        self.dirty = true;
        self.restored = true;
    }

    /// Returns whether the file must be read again, because nothing protects the old text now.
    pub fn typed(&mut self, length: usize, text: impl FnOnce() -> SharedString) -> bool {
        // Wait for the next pause instead of saving in the middle of a word.
        self.forget_automatic();
        self.dirty = length != self.baseline.len() || text() != self.baseline;
        !self.dirty && self.changed
    }

    /// Takes what is on disk, and returns what to show if that replaces the current text.
    pub fn read(
        &mut self,
        content: io::Result<FileContent>,
        composing: bool,
        shown: bool,
    ) -> Option<Shown> {
        if self.saving() {
            return None;
        }
        self.missing = matches!(content, Ok(FileContent::Missing));
        let original = self.original.as_ref().map(|doc| doc.revision);
        let same = match &content {
            Ok(FileContent::Text(doc)) => original == Some(doc.revision),
            // Our own save can remove the text that the encoding was detected from.
            Ok(FileContent::ReadOnly(_, revision)) => {
                let same = original == Some(*revision);
                self.guessed = same && self.restored;
                same && !self.restored
            }
            _ => false,
        };
        if self.dirty || composing {
            self.changed = !same && content.is_ok();
            return None;
        }
        if same || (shown && (self.missing || content.is_err())) {
            return None;
        }
        self.changed = false;
        self.restored = false;
        self.guessed = false;
        self.original = None;
        Some(match content {
            Ok(FileContent::Text(doc)) => {
                let text = doc.normalized();
                self.baseline = text.clone().into();
                self.original = Some(Arc::new(doc));
                Shown::Text(text)
            }
            Ok(FileContent::ReadOnly(text, _)) => {
                self.baseline = text.clone().into();
                Shown::Text(text)
            }
            Ok(FileContent::Image(bytes)) => Shown::Image(bytes),
            Ok(FileContent::Binary) => Shown::Message("Binary file"),
            Ok(FileContent::TooLarge) => Shown::Message("File too large"),
            Ok(FileContent::Missing) | Err(_) => Shown::Message("Cannot open file"),
        })
    }

    pub fn save(&mut self, intent: Intent, hold: Hold) -> Start {
        let Some(original) = self.original.clone() else {
            return Start::Nothing;
        };
        let automatic = intent == Intent::Automatic;
        // Only the user can decide what happens to a file that something else changed.
        if automatic && (self.changed || self.missing) || !(self.unsaved() || self.missing) {
            return Start::Nothing;
        }
        if self.saving() || hold == Hold::Moving {
            if !automatic || self.owed.is_none() {
                self.owed = Some(intent);
            }
            return Start::Nothing;
        }
        if hold == Hold::Input {
            return Start::Retry;
        }
        if self.guessed {
            return Start::Refuse;
        }
        self.saving = Some(intent);
        let expected = match intent {
            Intent::Manual {
                overwrite: Some(revision),
                ..
            } => revision,
            _ => original.revision,
        };
        Start::Write { original, expected }
    }

    /// `written` is the text handed to the save, and `now` what the user has typed since.
    pub fn saved(
        &mut self,
        result: io::Result<Save>,
        written: SharedString,
        now: SharedString,
    ) -> Finish {
        let intent = self.saving.take();
        let close = matches!(intent, Some(Intent::Manual { close: true, .. }));
        match result {
            Ok(Save::Saved(doc)) => {
                self.original = Some(Arc::new(doc));
                self.dirty = now != written;
                self.baseline = written;
                self.changed = false;
                self.missing = false;
                self.restored = false;
                if close && !self.dirty {
                    Finish::Close
                } else {
                    Finish::Saved
                }
            }
            Ok(Save::Changed(actual)) => {
                self.owed = None;
                self.changed = true;
                match intent {
                    Some(Intent::Automatic) => Finish::Changed,
                    _ => Finish::Ask { actual, close },
                }
            }
            Err(error) => {
                // The user has been told. Trying again by itself would repeat the message.
                self.owed = None;
                Finish::Failed(error)
            }
        }
    }

    /// Only what the user asked for stays owed.
    pub fn forget_automatic(&mut self) {
        self.owed = self.owed.filter(|intent| *intent != Intent::Automatic);
    }

    /// The save to start now that the file is no longer busy.
    pub fn take_owed(&mut self) -> Option<Intent> {
        self.owed.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLOSE: Intent = Intent::Manual {
        overwrite: None,
        close: true,
    };
    const MANUAL: Intent = Intent::Manual {
        overwrite: None,
        close: false,
    };

    fn doc(text: &str, revision: u8) -> Document {
        Document {
            encoding: gsp_core::Encoding::Utf8,
            text: text.into(),
            revision: [revision; 32],
        }
    }

    fn disk(text: &str, revision: u8) -> io::Result<FileContent> {
        Ok(FileContent::Text(doc(text, revision)))
    }

    fn open() -> Edits {
        let mut edits = Edits::default();
        let shown = edits.read(disk("old", 1), false, false);
        assert_eq!(shown, Some(Shown::Text("old".into())));
        edits
    }

    fn typed(text: &str) -> Edits {
        let mut edits = open();
        assert!(!edits.typed(text.len(), || text.to_owned().into()));
        edits
    }

    fn finish(edits: &mut Edits, text: &'static str, revision: u8, now: &'static str) -> Finish {
        edits.saved(
            Ok(Save::Saved(doc(text, revision))),
            text.into(),
            now.into(),
        )
    }

    fn writes(start: Start) -> bool {
        matches!(start, Start::Write { .. })
    }

    #[test]
    fn an_automatic_save_waits_for_a_dialog() {
        let mut edits = typed("new");
        assert_eq!(edits.save(Intent::Automatic, Hold::Input), Start::Retry);
        assert!(writes(edits.save(Intent::Automatic, Hold::None)));
    }

    #[test]
    fn a_save_asked_for_while_the_file_is_busy_runs_afterwards() {
        let mut edits = typed("new");
        assert_eq!(edits.save(MANUAL, Hold::Moving), Start::Nothing);
        assert_eq!(edits.save(Intent::Automatic, Hold::Moving), Start::Nothing);
        assert_eq!(edits.take_owed(), Some(MANUAL));

        assert!(writes(edits.save(Intent::Automatic, Hold::None)));
        assert_eq!(edits.read(disk("other", 9), false, true), None);
        edits.typed(5, || "newer".into());
        assert_eq!(edits.save(Intent::Automatic, Hold::None), Start::Nothing);
        assert!(matches!(
            finish(&mut edits, "new", 2, "newer"),
            Finish::Saved
        ));
        assert!(edits.dirty());
        let again = edits.take_owed().unwrap();
        assert!(writes(edits.save(again, Hold::None)));
        assert!(matches!(
            finish(&mut edits, "newer", 3, "newer"),
            Finish::Saved
        ));
        assert_eq!((edits.dirty(), edits.take_owed()), (false, None));
    }

    #[test]
    fn turning_automatic_saves_off_keeps_only_what_the_user_asked_for() {
        for (intent, left) in [(Intent::Automatic, None), (MANUAL, Some(MANUAL))] {
            let mut edits = typed("new");
            edits.save(intent, Hold::Moving);
            edits.forget_automatic();
            assert_eq!(edits.take_owed(), left);
        }
    }

    #[test]
    fn a_failed_save_keeps_the_edits_and_does_not_repeat_itself() {
        let mut edits = typed("new");
        edits.save(Intent::Automatic, Hold::None);
        edits.save(Intent::Automatic, Hold::None);
        let failed = edits.saved(
            Err(io::ErrorKind::PermissionDenied.into()),
            "new".into(),
            "new".into(),
        );
        assert!(matches!(failed, Finish::Failed(_)));
        assert_eq!((edits.dirty(), edits.take_owed()), (true, None));
        assert!(writes(edits.save(MANUAL, Hold::None)));
    }

    #[test]
    fn closing_waits_for_text_typed_during_the_save() {
        for (now, closes) in [("new", true), ("newer", false)] {
            let mut edits = typed("new");
            edits.save(CLOSE, Hold::None);
            let finish = finish(&mut edits, "new", 2, now);
            assert_eq!(matches!(finish, Finish::Close), closes);
            assert_eq!(edits.dirty(), !closes);
        }
    }

    #[test]
    fn only_the_user_overwrites_a_file_changed_on_disk() {
        let mut edits = typed("new");
        assert_eq!(edits.read(disk("theirs", 2), false, true), None);
        assert!(edits.conflict());
        assert_eq!(edits.save(Intent::Automatic, Hold::None), Start::Nothing);
        assert!(writes(edits.save(MANUAL, Hold::None)));
        let asked = edits.saved(Ok(Save::Changed([2; 32])), "new".into(), "new".into());
        let Finish::Ask { actual, close } = asked else {
            panic!("{asked:?}")
        };
        let overwrite = Intent::Manual {
            overwrite: Some(actual),
            close,
        };
        let Start::Write { expected, .. } = edits.save(overwrite, Hold::None) else {
            panic!()
        };
        assert_eq!(expected, [2; 32]);

        // Undoing every edit takes the version on disk.
        let mut edits = typed("new");
        edits.read(disk("theirs", 2), false, true);
        assert!(edits.typed(3, || "old".into()));
        let shown = edits.read(disk("theirs", 2), false, true);
        assert_eq!(shown, Some(Shown::Text("theirs".into())));
    }

    #[test]
    fn a_deleted_file_keeps_its_text_and_only_a_manual_save_recreates_it() {
        let mut edits = open();
        assert_eq!(edits.read(Ok(FileContent::Missing), false, true), None);
        assert!(edits.missing() && !edits.dirty());
        assert_eq!(edits.save(Intent::Automatic, Hold::None), Start::Nothing);
        assert!(writes(edits.save(MANUAL, Hold::None)));
    }

    #[test]
    fn composing_text_is_never_replaced() {
        let mut edits = open();
        assert_eq!(edits.read(disk("theirs", 2), true, true), None);
        assert!(!edits.conflict(), "nothing typed yet");
        let shown = edits.read(disk("theirs", 2), false, true);
        assert_eq!(shown, Some(Shown::Text("theirs".into())));
    }

    #[test]
    fn a_restored_draft_keeps_the_version_it_is_based_on() {
        let mut edits = Edits::default();
        edits.restore(doc("old", 1));
        assert_eq!(edits.draft(), Some(&doc("old", 1)));
        assert_eq!(edits.read(disk("old", 1), false, true), None);
        assert!(!edits.conflict());
        edits.read(disk("theirs", 2), false, true);
        assert!(edits.conflict());
    }

    fn guessed(text: &str, revision: u8) -> io::Result<FileContent> {
        Ok(FileContent::ReadOnly(text.into(), [revision; 32]))
    }

    #[test]
    fn saved_text_stays_editable_when_its_encoding_can_no_longer_be_detected() {
        for now in ["new", "newer"] {
            let mut edits = typed("new");
            edits.save(MANUAL, Hold::None);
            finish(&mut edits, "new", 2, now);
            assert_eq!(edits.read(guessed("?", 2), false, true), None);
            assert!(edits.editable() && !edits.conflict());
            assert_eq!(edits.dirty(), now == "newer");
        }
        // Someone else's text in an unknown encoding is a conflict for unsaved edits only.
        let mut edits = typed("new");
        assert_eq!(edits.read(guessed("?", 2), false, true), None);
        assert!(edits.conflict() && edits.editable());
        let mut edits = open();
        let shown = edits.read(guessed("?", 2), false, true);
        assert_eq!(shown, Some(Shown::Text("?".into())));
        assert!(!edits.editable());
    }

    #[test]
    fn a_restored_draft_is_not_saved_in_a_guessed_encoding() {
        let mut edits = Edits::default();
        edits.restore(doc("old", 1));
        assert_eq!(edits.read(guessed("?", 1), false, true), None);
        assert_eq!(edits.draft(), Some(&doc("old", 1)));
        assert_eq!(edits.save(Intent::Automatic, Hold::None), Start::Nothing);
        assert_eq!(edits.save(MANUAL, Hold::None), Start::Refuse);
        // Undoing the draft takes the version on disk.
        assert!(edits.typed(3, || "old".into()));
        let shown = edits.read(guessed("?", 1), false, true);
        assert_eq!(shown, Some(Shown::Text("?".into())));
        assert!(!edits.editable());
    }
}
