//! 2.0.12: IME composition (Microsoft Pinyin and the other input methods) in the flyout's own
//! text boxes: the search, the new event fields and the ICS fields. The flyout draws the text
//! being composed (the preedit) underlined at the caret, inserts the result once, places the
//! IME's candidate list at the caret, and leaves Enter, Escape and Backspace to the IME while a
//! composition is open (they choose, cancel or edit it, never submit the form or close the
//! flyout). The window procedure turns the WM_IME_* messages into `ImeEv` (main.rs).

/// One IME message, as the window procedure read it
#[derive(Clone, Debug, PartialEq)]
pub enum ImeEv {
    /// WM_IME_STARTCOMPOSITION
    Start,
    /// WM_IME_COMPOSITION: the text committed (GCS_RESULTSTR), the text still being composed
    /// (GCS_COMPSTR, empty when the IME cleared it) and the cursor in it (GCS_CURSORPOS, in
    /// UTF-16 units)
    Comp { result: Option<String>, comp: Option<String>, cursor: Option<u32> },
    /// WM_IME_ENDCOMPOSITION
    End,
}

/// The composition of the focused text box
#[derive(Default, Debug)]
pub struct Ime {
    pub composing: bool,
    /// the text being composed, drawn underlined after the field's value
    pub preedit: String,
    /// the cursor in `preedit`, in characters
    pub cursor: usize,
}

/// VK_PROCESSKEY: a key the IME took
pub const VK_PROCESSKEY: u32 = 0xE5;

impl Ime {
    /// Applies one IME message; returns the text to insert into the field (once)
    pub fn on(&mut self, ev: ImeEv) -> Option<String> {
        match ev {
            ImeEv::Start => { self.composing = true; self.preedit.clear(); self.cursor = 0; None }
            ImeEv::Comp { result, comp, cursor } => {
                if let Some(c) = comp {
                    self.preedit = c.chars().filter(|c| !c.is_control()).collect();
                    // the IME's cursor is in UTF-16 units: back to characters
                    let units = cursor.map(|u| u as usize).unwrap_or(usize::MAX);
                    let (mut n, mut k) = (0usize, 0usize);
                    for ch in self.preedit.chars() { if n + ch.len_utf16() > units { break; } n += ch.len_utf16(); k += 1; }
                    self.cursor = k;
                } else if result.is_some() {
                    // a result without a new composition string: the composition is done
                    self.preedit.clear();
                    self.cursor = 0;
                }
                let r: String = result?.chars().filter(|c| !c.is_control()).collect();
                // no WM_CHAR copy follows (WM_IME_COMPOSITION never reaches DefWindowProc), so
                // nothing typed after it is ever taken for one (2.0.12 review: a raw commit of
                // "a" ate the next "a" typed)
                if r.is_empty() { return None; }
                Some(r)
            }
            ImeEv::End => { self.composing = false; self.preedit.clear(); self.cursor = 0; None }
        }
    }
    /// A key the app must leave alone: the IME took it, or a composition is open
    pub fn owns_key(&self, vk: u32) -> bool { vk == VK_PROCESSKEY || self.composing }
    /// The field lost the keyboard: whatever was being composed is dropped
    pub fn reset(&mut self) { *self = Ime::default(); }
    /// the preedit up to the cursor (for the caret)
    pub fn before_cursor(&self) -> String { self.preedit.chars().take(self.cursor).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comp(c: &str) -> ImeEv { ImeEv::Comp { result: None, comp: Some(c.into()), cursor: Some(c.encode_utf16().count() as u32) } }

    /// Microsoft Pinyin: x i a t i a n, Space picks the first candidate (夏天)
    #[test]
    fn ime1_pinyin_result_is_inserted_once_and_the_preedit_shows_while_typing() {
        let mut ime = Ime::default();
        let mut inserted = String::new();
        let mut feed = |ime: &mut Ime, e: ImeEv| { if let Some(t) = ime.on(e) { inserted.push_str(&t); } };
        feed(&mut ime, ImeEv::Start);
        assert!(ime.composing && ime.owns_key(0x0D) && ime.owns_key(0x1B), "Enter and Escape belong to the IME");
        for p in ["x", "xi", "xia", "xia't", "xia'ti", "xia'tia", "xia'tian"] { feed(&mut ime, comp(p)); assert_eq!(ime.preedit, p); }
        assert_eq!(ime.cursor, 8);
        // Space: result and an empty composition in one message, then the end
        feed(&mut ime, ImeEv::Comp { result: Some("夏天".into()), comp: None, cursor: None });
        assert_eq!(ime.preedit, "");
        feed(&mut ime, ImeEv::End);
        assert!(!ime.composing && !ime.owns_key(0x0D));
        drop(feed);
        assert_eq!(inserted, "夏天");
    }

    #[test]
    fn ime2_escape_cancels_and_nothing_is_inserted() {
        let mut ime = Ime::default();
        assert_eq!(ime.on(ImeEv::Start), None);
        assert_eq!(ime.on(comp("xiatian")), None);
        // Escape: the IME clears the composition, then ends it; the key came as VK_PROCESSKEY
        assert!(ime.owns_key(VK_PROCESSKEY));
        assert_eq!(ime.on(ImeEv::Comp { result: None, comp: Some(String::new()), cursor: Some(0) }), None);
        assert_eq!(ime.on(ImeEv::End), None);
        assert_eq!((ime.composing, ime.preedit.as_str()), (false, ""));
        // after it, Enter and Escape are the app's again
        assert!(!ime.owns_key(0x0D) && !ime.owns_key(0x1B));
    }

    #[test]
    fn ime3_a_result_with_the_next_composition_and_a_cursor_in_the_middle() {
        let mut ime = Ime::default();
        ime.on(ImeEv::Start);
        // a phrase confirmed in two parts: the first part comes with the rest still composed
        assert_eq!(ime.on(ImeEv::Comp { result: Some("会议".into()), comp: Some("shi".into()), cursor: Some(1) }).as_deref(), Some("会议"));
        assert_eq!((ime.preedit.as_str(), ime.cursor, ime.before_cursor().as_str()), ("shi", 1, "s"));
        // a cursor in UTF-16 units after an emoji (two units)
        ime.on(ImeEv::Comp { result: None, comp: Some("🌴ab".into()), cursor: Some(3) });
        assert_eq!(ime.cursor, 2);
        assert_eq!(ime.on(ImeEv::Comp { result: Some("室".into()), comp: Some(String::new()), cursor: Some(0) }).as_deref(), Some("室"));
        // control characters never reach a field
        assert_eq!(ime.on(ImeEv::Comp { result: Some("\r\n".into()), comp: None, cursor: None }), None);
        ime.reset();
        assert!(!ime.composing && ime.preedit.is_empty());
    }
}
