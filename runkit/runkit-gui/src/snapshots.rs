//! State of the Snapshots page. The list is readable by root only, so it is loaded on request and
//! every action goes to `runkit-snapshot-helper`; each change brings the new list back.

use runkit_core::Paths;
use runkit_core::snapshots::{
    Action, Entry, PackageChange, Support, booted_snapshot, check_description, detect, parse_list,
    parse_packages,
};

#[derive(Debug, Clone, Default)]
pub struct SnapState {
    /// `None` without snapper or its config for `/`.
    pub support: Option<Support>,
    /// pkexec, the snapshot helper and its policy are installed.
    pub helper_ok: bool,
    /// The running system is this snapshot, not the normal root.
    pub booted: Option<u32>,
    /// `None` until loaded, newest first.
    pub list: Option<Vec<Entry>>,
    pub selected: Option<u32>,
    pub draft: String,
    pub important: bool,
    /// What changed since this snapshot.
    pub packages: Option<(u32, Vec<PackageChange>)>,
    /// The delete question.
    pub confirm: Option<Entry>,
    /// Taken by `app.rs`, which runs the helper off the UI thread.
    pub job: Option<Action>,
}

impl SnapState {
    pub fn new(paths: &Paths) -> SnapState {
        SnapState {
            support: detect(paths),
            booted: booted_snapshot(paths),
            ..SnapState::default()
        }
    }

    pub fn usable(&self) -> bool {
        self.support.is_some() && self.helper_ok
    }

    pub fn current(&self) -> Option<&Entry> {
        let n = self.selected?;
        self.list.as_ref()?.iter().find(|e| e.number == n)
    }

    /// The create action for the text box, or why there is none yet.
    pub fn draft_action(&self) -> Result<Action, String> {
        check_description(&self.draft)?;
        Ok(Action::Create {
            description: self.draft.clone(),
            important: self.important,
        })
    }

    /// Takes in what a successful action printed.
    pub fn loaded(&mut self, action: &Action, output: Option<&str>) -> Result<(), String> {
        if let Action::Create { .. } = action {
            self.draft.clear();
            self.important = false;
        }
        if let Action::Packages(at) = action {
            let text = output.ok_or("the package lists could not be read")?;
            self.packages = Some((at.number, parse_packages(text)));
            return Ok(());
        }
        self.list = None;
        let list = parse_list(output.ok_or("the new list could not be read: load it again")?)?;
        if !list.iter().any(|e| Some(e.number) == self.selected) {
            self.selected = None;
        }
        self.packages = None;
        self.list = Some(list);
        Ok(())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const LIST: &str = r#"{"root":[
        {"number":0,"type":"single","date":"","description":"current","cleanup":"","userdata":null},
        {"number":7,"type":"single","date":"2026-12-22 01:02:03","description":"first","cleanup":"number","userdata":null},
        {"number":8,"type":"single","date":"2026-12-22 02:02:03","description":"<b>second</b>","cleanup":"number","userdata":{"important":"yes"}}]}"#;

    #[test]
    fn the_list_follows_every_change() {
        let mut s = SnapState {
            selected: Some(9),
            draft: "x".into(),
            important: true,
            ..SnapState::default()
        };
        let create = s.draft_action().unwrap();
        s.loaded(&create, Some(LIST)).unwrap();
        assert_eq!(s.list.as_ref().unwrap().len(), 2);
        assert!(s.selected.is_none() && s.draft.is_empty() && !s.important);
        assert!(s.draft_action().is_err(), "an empty description");
        // The action worked but the list did not come: no stale list stays on screen.
        assert!(s.loaded(&create, None).is_err() && s.list.is_none());
    }
}
