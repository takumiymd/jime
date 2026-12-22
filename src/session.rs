use crate::converter::{Candidate, ConversionResult, Converter, Segment};
use crate::kana::{
    hiragana_to_katakana, to_fullwidth_ascii, to_halfwidth_ascii, to_halfwidth_katakana,
};
use crate::romaji::compose_romaji;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Idle,
    Composing,
    Converting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCommand {
    Char(char),
    Space,
    ShiftSpace,
    Tab,
    ShiftTab,
    Enter,
    Backspace,
    Escape,
    Left,
    Right,
    ShiftLeft,
    ShiftRight,
    Up,
    Down,
    PageUp,
    PageDown,
    F6,
    F7,
    F8,
    F9,
    F10,
    CtrlJ,
    CtrlK,
    CtrlL,
    SelectCandidate(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreeditPart {
    pub text: String,
    pub highlighted: bool,
    pub underlined: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionResponse {
    pub handled: bool,
    pub committed: Option<String>,
    pub preedit: Vec<PreeditPart>,
    pub candidates: Vec<Candidate>,
    pub selected_candidate: usize,
    pub state: SessionState,
}

pub struct InputSession {
    converter: Converter,
    state: SessionState,
    raw_romaji: String,
    conversion: Option<ConversionResult>,
    /// Segments of `conversion` the user resized or forced to a kana or romaji form.
    /// The history learns from these and from picks other than the first candidate.
    shaped: Vec<usize>,
    /// The text before the cursor, at most [`MAX_CONTEXT`] characters: what the app
    /// reports, or else what was committed since the field was last reset. Kept in
    /// memory only; Kanaformer reads it when converting.
    context: String,
}

pub const MAX_CONTEXT: usize = crate::kanaformer::MAX_CONTEXT;

impl Default for InputSession {
    fn default() -> Self {
        Self::new()
    }
}

impl InputSession {
    pub fn new() -> Self {
        Self {
            converter: Converter::new(),
            state: SessionState::Idle,
            raw_romaji: String::new(),
            conversion: None,
            shaped: Vec::new(),
            context: String::new(),
        }
    }

    pub fn converter(&self) -> &Converter {
        &self.converter
    }

    pub fn converter_mut(&mut self) -> &mut Converter {
        &mut self.converter
    }

    pub fn state(&self) -> SessionState {
        self.state
    }

    pub fn reset(&mut self) {
        self.state = SessionState::Idle;
        self.raw_romaji.clear();
        self.conversion = None;
        self.shaped.clear();
    }

    pub fn context(&self) -> &str {
        &self.context
    }

    pub fn set_context(&mut self, text: &str) {
        self.context.clear();
        self.push_context(text);
    }

    pub fn push_context(&mut self, text: &str) {
        self.context.push_str(text);
        let extra = self.context.chars().count().saturating_sub(MAX_CONTEXT);
        if extra > 0 {
            let cut = self.context.char_indices().nth(extra).map_or(0, |(i, _)| i);
            self.context.drain(..cut);
        }
    }

    pub fn context_backspace(&mut self) {
        self.context.pop();
    }

    pub fn forget_context(&mut self) {
        self.context.clear();
    }

    pub fn current_hiragana(&self, flush_n: bool) -> String {
        let out = compose_romaji(&self.raw_romaji, flush_n);
        format!("{}{}", out.converted, out.pending)
    }

    pub fn handle_key(&mut self, cmd: KeyCommand) -> SessionResponse {
        let resp = self.dispatch(cmd);
        if let Some(text) = &resp.committed {
            self.push_context(text);
        }
        resp
    }

    fn dispatch(&mut self, cmd: KeyCommand) -> SessionResponse {
        match cmd {
            KeyCommand::Char(ch) => self.on_char(ch),
            KeyCommand::Space | KeyCommand::Tab | KeyCommand::Down => self.on_next_candidate(),
            KeyCommand::ShiftTab | KeyCommand::Up => self.on_prev_candidate(),
            KeyCommand::ShiftSpace | KeyCommand::CtrlK | KeyCommand::F7 => {
                self.on_force_transform(TransformKind::FullKatakana)
            }
            KeyCommand::CtrlJ | KeyCommand::F6 => self.on_force_transform(TransformKind::Hiragana),
            KeyCommand::F8 => self.on_force_transform(TransformKind::HalfKatakana),
            KeyCommand::F9 => self.on_force_transform(TransformKind::FullAscii),
            KeyCommand::CtrlL | KeyCommand::F10 => {
                self.on_force_transform(TransformKind::HalfAscii)
            }
            KeyCommand::Enter => self.on_enter(),
            KeyCommand::Backspace => self.on_backspace(),
            KeyCommand::Escape => self.on_escape(),
            KeyCommand::Left => self.on_move_segment(-1),
            KeyCommand::Right => self.on_move_segment(1),
            KeyCommand::ShiftLeft => self.on_resize_segment(-1),
            KeyCommand::ShiftRight => self.on_resize_segment(1),
            KeyCommand::PageUp => self.on_page(-1),
            KeyCommand::PageDown => self.on_page(1),
            KeyCommand::SelectCandidate(idx) => self.on_select_candidate(idx),
        }
    }

    fn on_char(&mut self, ch: char) -> SessionResponse {
        let mut committed = None;
        if self.state == SessionState::Converting {
            committed = Some(self.commit_active_conversion());
        }
        self.raw_romaji.push(ch);
        self.state = SessionState::Composing;
        let mut resp = self.snapshot(true);
        resp.committed = committed;
        resp
    }

    fn on_next_candidate(&mut self) -> SessionResponse {
        match self.state {
            SessionState::Idle => self.snapshot(false),
            SessionState::Composing => {
                let hira = self.current_hiragana(true);
                let conv =
                    self.converter
                        .convert_after(&self.context, &hira, Some(&self.raw_romaji));
                self.conversion = Some(conv);
                self.shaped.clear();
                self.state = SessionState::Converting;
                self.snapshot(true)
            }
            SessionState::Converting => {
                if let Some(ref mut conv) = self.conversion {
                    if let Some(seg) = conv.segments.get_mut(conv.active_segment) {
                        if !seg.candidates.is_empty() {
                            seg.selected = (seg.selected + 1) % seg.candidates.len();
                        }
                    }
                }
                self.snapshot(true)
            }
        }
    }

    fn on_prev_candidate(&mut self) -> SessionResponse {
        match self.state {
            SessionState::Idle => self.snapshot(false),
            SessionState::Composing => self.snapshot(true),
            SessionState::Converting => {
                if let Some(ref mut conv) = self.conversion {
                    if let Some(seg) = conv.segments.get_mut(conv.active_segment) {
                        if !seg.candidates.is_empty() {
                            if seg.selected == 0 {
                                seg.selected = seg.candidates.len() - 1;
                            } else {
                                seg.selected -= 1;
                            }
                        }
                    }
                }
                self.snapshot(true)
            }
        }
    }

    fn on_page(&mut self, dir: isize) -> SessionResponse {
        match self.state {
            SessionState::Idle => self.snapshot(false),
            SessionState::Composing => self.snapshot(true),
            SessionState::Converting => {
                if let Some(ref mut conv) = self.conversion {
                    if let Some(seg) = conv.segments.get_mut(conv.active_segment) {
                        if !seg.candidates.is_empty() {
                            let step = dir * 9;
                            let len = seg.candidates.len() as isize;
                            let next = (seg.selected as isize + step).clamp(0, len - 1) as usize;
                            seg.selected = next;
                        }
                    }
                }
                self.snapshot(true)
            }
        }
    }

    fn on_select_candidate(&mut self, idx: usize) -> SessionResponse {
        if self.state != SessionState::Converting {
            return self.snapshot(false);
        }
        if let Some(ref mut conv) = self.conversion {
            if let Some(seg) = conv.segments.get_mut(conv.active_segment) {
                if idx < seg.candidates.len() {
                    seg.selected = idx;
                }
            }
            if conv.active_segment + 1 < conv.segments.len() {
                conv.active_segment += 1;
                return self.snapshot(true);
            }
        }
        self.on_enter()
    }

    fn on_force_transform(&mut self, kind: TransformKind) -> SessionResponse {
        if self.state == SessionState::Idle {
            return self.snapshot(false);
        }
        let hira = self.current_hiragana(true);
        let target = match kind {
            TransformKind::Hiragana => hira.clone(),
            TransformKind::FullKatakana => hiragana_to_katakana(&hira),
            TransformKind::HalfKatakana => to_halfwidth_katakana(&hira),
            TransformKind::FullAscii => to_fullwidth_ascii(&self.raw_romaji),
            TransformKind::HalfAscii => to_halfwidth_ascii(&self.raw_romaji),
        };
        let label = match kind {
            TransformKind::Hiragana => "ひらがな",
            TransformKind::FullKatakana => "カタカナ",
            TransformKind::HalfKatakana => "半角カタカナ",
            TransformKind::FullAscii => "全角英数",
            TransformKind::HalfAscii => "英数",
        };
        let mut candidates = vec![
            Candidate {
                surface: target.clone(),
                reading: hira.clone(),
                label: label.to_string(),
                cost: 0,
            },
            Candidate {
                surface: hiragana_to_katakana(&hira),
                reading: hira.clone(),
                label: "カタカナ".to_string(),
                cost: 50,
            },
            Candidate {
                surface: hira.clone(),
                reading: hira.clone(),
                label: "ひらがな".to_string(),
                cost: 100,
            },
            Candidate {
                surface: to_halfwidth_katakana(&hira),
                reading: hira.clone(),
                label: "半角カタカナ".to_string(),
                cost: 150,
            },
            Candidate {
                surface: self.raw_romaji.clone(),
                reading: hira.clone(),
                label: "英数".to_string(),
                cost: 200,
            },
            Candidate {
                surface: to_fullwidth_ascii(&self.raw_romaji),
                reading: hira.clone(),
                label: "全角英数".to_string(),
                cost: 250,
            },
        ];
        let mut seen = std::collections::HashSet::new();
        candidates.retain(|c| seen.insert(c.surface.clone()));

        self.conversion = Some(ConversionResult {
            input_reading: hira.clone(),
            normalized_reading: hira.clone(),
            segments: vec![Segment {
                reading: hira,
                candidates,
                selected: 0,
            }],
            active_segment: 0,
            sentence_candidates: vec![target],
        });
        self.shaped = vec![0];
        self.state = SessionState::Converting;
        self.snapshot(true)
    }

    fn on_enter(&mut self) -> SessionResponse {
        match self.state {
            SessionState::Idle => self.snapshot(false),
            SessionState::Composing => {
                let text = self.current_hiragana(true);
                self.reset();
                let mut resp = self.snapshot(true);
                resp.committed = Some(text);
                resp
            }
            SessionState::Converting => {
                let text = self.commit_active_conversion();
                let mut resp = self.snapshot(true);
                resp.committed = Some(text);
                resp
            }
        }
    }

    fn on_backspace(&mut self) -> SessionResponse {
        match self.state {
            SessionState::Idle => self.snapshot(false),
            SessionState::Converting => {
                self.conversion = None;
                self.shaped.clear();
                self.state = SessionState::Composing;
                self.snapshot(true)
            }
            SessionState::Composing => {
                let prev = compose_romaji(&self.raw_romaji, false);
                if !prev.pending.is_empty() {
                    self.raw_romaji.pop();
                } else {
                    let prev_len = prev.converted.chars().count();
                    while !self.raw_romaji.is_empty() {
                        self.raw_romaji.pop();
                        let cur = compose_romaji(&self.raw_romaji, false);
                        if cur.pending.is_empty()
                            && prev.converted.starts_with(&cur.converted)
                            && cur.converted.chars().count() < prev_len
                        {
                            break;
                        }
                        if cur.pending == "n" {
                            let with_n = format!("{}ん", cur.converted);
                            if prev.converted.starts_with(&with_n)
                                && with_n.chars().count() < prev_len
                            {
                                self.raw_romaji.push('n');
                                break;
                            }
                        }
                    }
                }
                if self.raw_romaji.is_empty() {
                    self.reset();
                }
                self.snapshot(true)
            }
        }
    }

    fn on_escape(&mut self) -> SessionResponse {
        match self.state {
            SessionState::Idle => self.snapshot(false),
            SessionState::Converting => {
                self.conversion = None;
                self.shaped.clear();
                self.state = SessionState::Composing;
                self.snapshot(true)
            }
            SessionState::Composing => {
                self.reset();
                self.snapshot(true)
            }
        }
    }

    fn on_move_segment(&mut self, delta: isize) -> SessionResponse {
        match self.state {
            SessionState::Idle => return self.snapshot(false),
            SessionState::Composing => return self.snapshot(true),
            SessionState::Converting => {}
        }
        if let Some(ref mut conv) = self.conversion {
            if !conv.segments.is_empty() {
                let len = conv.segments.len() as isize;
                let next = (conv.active_segment as isize + delta).rem_euclid(len) as usize;
                conv.active_segment = next;
            }
        }
        self.snapshot(true)
    }

    fn on_resize_segment(&mut self, delta_chars: isize) -> SessionResponse {
        match self.state {
            SessionState::Idle => return self.snapshot(false),
            SessionState::Composing => return self.snapshot(true),
            SessionState::Converting => {}
        }
        if let Some(mut conv) = self.conversion.take() {
            let active = conv.active_segment;
            let before = conv.segments.get(active).map(|s| s.reading.len());
            self.converter
                .resize_segment(&mut conv, active, delta_chars);
            // The segments after it were converted afresh.
            if conv.segments.get(active).map(|s| s.reading.len()) != before {
                self.shaped.retain(|&i| i < active);
                self.shaped.push(active);
            }
            self.conversion = Some(conv);
        }
        self.snapshot(true)
    }

    fn commit_active_conversion(&mut self) -> String {
        let mut out = String::new();
        if let Some(conv) = self.conversion.take() {
            // Learn only what the user chose: counting accepted suggestions would make
            // everyday words ever cheaper until they split other words.
            let mut learned = false;
            {
                let mut hist = self.converter.history_mut();
                for (i, seg) in conv.segments.iter().enumerate() {
                    let surf = seg.current_surface();
                    if seg.selected != 0 || self.shaped.contains(&i) {
                        hist.record_segment(&seg.reading, surf);
                        learned = true;
                    }
                    out.push_str(surf);
                }
            }
            if learned {
                self.converter.save_history();
            }
        } else {
            out = self.current_hiragana(true);
        }
        self.reset();
        out
    }

    pub fn snapshot(&self, handled: bool) -> SessionResponse {
        match self.state {
            SessionState::Idle => SessionResponse {
                handled,
                committed: None,
                preedit: Vec::new(),
                candidates: Vec::new(),
                selected_candidate: 0,
                state: SessionState::Idle,
            },
            SessionState::Composing => {
                let text = self.current_hiragana(false);
                SessionResponse {
                    handled,
                    committed: None,
                    preedit: vec![PreeditPart {
                        text,
                        highlighted: false,
                        underlined: true,
                    }],
                    candidates: Vec::new(),
                    selected_candidate: 0,
                    state: SessionState::Composing,
                }
            }
            SessionState::Converting => {
                let mut preedit = Vec::new();
                let mut candidates = Vec::new();
                let mut selected_candidate = 0;

                if let Some(ref conv) = self.conversion {
                    for (idx, seg) in conv.segments.iter().enumerate() {
                        let is_active = idx == conv.active_segment;
                        preedit.push(PreeditPart {
                            text: seg.current_surface().to_string(),
                            highlighted: is_active,
                            underlined: true,
                        });
                        if is_active {
                            candidates = seg.candidates.clone();
                            selected_candidate = seg.selected;
                        }
                    }
                }

                SessionResponse {
                    handled,
                    committed: None,
                    preedit,
                    candidates,
                    selected_candidate,
                    state: SessionState::Converting,
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
enum TransformKind {
    Hiragana,
    FullKatakana,
    HalfKatakana,
    FullAscii,
    HalfAscii,
}
