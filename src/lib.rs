//! JIME: a contextual Japanese input method engine and kana-kanji converter.
//!
//! This library powers the `jime` command-line tool and the fcitx5 addon.
//!
//! ```
//! use jime::converter::Converter;
//!
//! let converter = Converter::isolated();
//! assert_eq!(converter.convert_romaji("hashiwohajikaraaruku").surface(), "橋を端から歩く");
//! assert_eq!(converter.convert_romaji("te").segments[0].candidates[0].surface, "テ");
//! ```
//!
//! - [`converter`]: romaji or kana to kanji-kana conversion with candidates per segment.
//! - [`session`]: keystroke-level input session (composing, converting, committing).
//! - [`ffi`]: C ABI used by the fcitx5 addon in `csrc/`.
//! - [`romaji`] and [`kana`]: romaji-to-kana and kana/width transforms.
//! - [`history`]: learning history and custom words.
//! - [`daemon`]: line-based JSON conversion server over a Unix socket.
#![allow(clippy::missing_safety_doc)]

pub mod benchmark;
pub mod collocation;
pub mod converter;
pub mod daemon;
pub mod ffi;
pub mod grammar;
pub mod history;
pub mod kana;
pub mod kanaformer;
pub mod learned;
pub mod lexicon;
pub(crate) mod math;
pub mod rerank;
pub mod romaji;
pub mod session;
pub mod train;

#[cfg(test)]
mod tests {
    use crate::benchmark::{parse_eval_cases, run_benchmarks, run_eval, SINGLE_MORA_ROMAJI};
    use crate::converter::Converter;
    use crate::ffi::{
        jime_session_candidate_count, jime_session_candidate_label, jime_session_candidate_surface,
        jime_session_committed, jime_session_flush, jime_session_free, jime_session_new,
        jime_session_preedit_count, jime_session_preedit_highlighted, jime_session_preedit_text,
        jime_session_process_key, jime_session_reset, jime_session_select_candidate,
        jime_session_selected_candidate,
    };
    use crate::history::UserHistory;
    use crate::kana::{
        hiragana_to_katakana, is_hiragana_char, is_katakana_char, is_single_mora_hiragana,
        katakana_to_hiragana, to_fullwidth_ascii, to_halfwidth_ascii, to_halfwidth_katakana,
    };
    use crate::lexicon::Lexicon;
    use crate::romaji::{romaji_to_hiragana, romaji_to_hiragana_stream, spells_n_as_nn};
    use crate::session::{InputSession, KeyCommand, SessionState};
    use std::ffi::CStr;
    use std::ptr;

    #[test]
    fn test_single_mora_katakana_rank_one() {
        let conv = Converter::new();
        for &(rom, hira, _) in SINGLE_MORA_ROMAJI {
            let res = conv.convert_romaji(rom);
            assert_eq!(res.segments.len(), 1);
            let expected_kata = hiragana_to_katakana(hira);
            assert_eq!(res.segments[0].candidates[0].surface, expected_kata);
            assert_eq!(res.segments[0].candidates[1].surface, hira);
        }
    }

    #[test]
    fn test_single_mora_voiced_and_handakuon_rank_one() {
        let conv = Converter::new();
        let voiced = [
            ("ga", "が", "ガ", "ｶﾞ"),
            ("gi", "ぎ", "ギ", "ｷﾞ"),
            ("gu", "ぐ", "グ", "ｸﾞ"),
            ("ge", "げ", "ゲ", "ｹﾞ"),
            ("go", "ご", "ゴ", "ｺﾞ"),
            ("za", "ざ", "ザ", "ｻﾞ"),
            ("ji", "じ", "ジ", "ｼﾞ"),
            ("zu", "ず", "ズ", "ｽﾞ"),
            ("ze", "ぜ", "ゼ", "ｾﾞ"),
            ("zo", "ぞ", "ゾ", "ｿﾞ"),
            ("da", "だ", "ダ", "ﾀﾞ"),
            ("di", "ぢ", "ヂ", "ﾁﾞ"),
            ("du", "づ", "ヅ", "ﾂﾞ"),
            ("de", "で", "デ", "ﾃﾞ"),
            ("do", "ど", "ド", "ﾄﾞ"),
            ("ba", "ば", "バ", "ﾊﾞ"),
            ("bi", "び", "ビ", "ﾋﾞ"),
            ("bu", "ぶ", "ブ", "ﾌﾞ"),
            ("be", "べ", "ベ", "ﾍﾞ"),
            ("bo", "ぼ", "ボ", "ﾎﾞ"),
            ("pa", "ぱ", "パ", "ﾊﾟ"),
            ("pi", "ぴ", "ピ", "ﾋﾟ"),
            ("pu", "ぷ", "プ", "ﾌﾟ"),
            ("pe", "ぺ", "ペ", "ﾍﾟ"),
            ("po", "ぽ", "ポ", "ﾎﾟ"),
            ("vu", "ゔ", "ヴ", "ｳﾞ"),
        ];
        for (rom, hira, kata, half) in voiced {
            let res = conv.convert_romaji(rom);
            assert_eq!(res.segments.len(), 1);
            assert_eq!(res.segments[0].candidates[0].surface, kata);
            assert_eq!(res.segments[0].candidates[1].surface, hira);
            assert!(res.segments[0].candidates.iter().any(|c| c.surface == half));
        }
    }

    #[test]
    fn test_single_mora_yoon_and_foreign_digraphs_rank_one() {
        let conv = Converter::new();
        let digraphs = [
            ("kya", "きゃ", "キャ"),
            ("kyu", "きゅ", "キュ"),
            ("kyo", "きょ", "キョ"),
            ("sha", "しゃ", "シャ"),
            ("shu", "しゅ", "シュ"),
            ("sho", "しょ", "ショ"),
            ("cha", "ちゃ", "チャ"),
            ("chu", "ちゅ", "チュ"),
            ("cho", "ちょ", "チョ"),
            ("nya", "にゃ", "ニャ"),
            ("nyu", "にゅ", "ニュ"),
            ("nyo", "にょ", "ニョ"),
            ("hya", "ひゃ", "ヒャ"),
            ("hyu", "ひゅ", "ヒュ"),
            ("hyo", "ひょ", "ヒョ"),
            ("mya", "みゃ", "ミャ"),
            ("myu", "みゅ", "ミュ"),
            ("myo", "みょ", "ミョ"),
            ("rya", "りゃ", "リャ"),
            ("ryu", "りゅ", "リュ"),
            ("ryo", "りょ", "リョ"),
            ("gya", "ぎゃ", "ギャ"),
            ("gyu", "ぎゅ", "ギュ"),
            ("gyo", "ぎょ", "ギョ"),
            ("ja", "じゃ", "ジャ"),
            ("ju", "じゅ", "ジュ"),
            ("jo", "じょ", "ジョ"),
            ("bya", "びゃ", "ビャ"),
            ("byu", "びゅ", "ビュ"),
            ("byo", "びょ", "ビョ"),
            ("pya", "ぴゃ", "ピャ"),
            ("pyu", "ぴゅ", "ピュ"),
            ("pyo", "ぴょ", "ピョ"),
            ("fa", "ふぁ", "ファ"),
            ("fi", "ふぃ", "フィ"),
            ("fe", "ふぇ", "フェ"),
            ("fo", "ふぉ", "フォ"),
            ("thi", "てぃ", "ティ"),
            ("dhi", "でぃ", "ディ"),
            ("wi", "うぃ", "ウィ"),
            ("we", "うぇ", "ウェ"),
            ("va", "ゔぁ", "ヴァ"),
            ("vi", "ゔぃ", "ヴィ"),
            ("ve", "ゔぇ", "ヴェ"),
            ("vo", "ゔぉ", "ヴォ"),
        ];
        for (rom, hira, kata) in digraphs {
            assert!(is_single_mora_hiragana(hira));
            let res = conv.convert_romaji(rom);
            assert_eq!(res.segments.len(), 1);
            assert_eq!(res.segments[0].candidates[0].surface, kata);
            assert_eq!(res.segments[0].candidates[1].surface, hira);
        }
        assert!(!is_single_mora_hiragana("んぁ"));
        assert!(!is_single_mora_hiragana("っゃ"));
        assert!(!is_single_mora_hiragana("ぁぁ"));
    }

    #[test]
    fn test_single_mora_session_space_and_n_flush() {
        let mut sess = InputSession::new();
        let r1 = sess.handle_key(KeyCommand::Char('t'));
        assert_eq!(r1.state, SessionState::Composing);
        let r2 = sess.handle_key(KeyCommand::Char('e'));
        assert_eq!(r2.preedit[0].text, "て");

        let r3 = sess.handle_key(KeyCommand::Space);
        assert_eq!(r3.state, SessionState::Converting);
        assert_eq!(r3.preedit[0].text, "テ");
        assert_eq!(r3.candidates[0].surface, "テ");
        assert_eq!(r3.candidates[1].surface, "て");
        assert_eq!(r3.candidates[2].surface, "手");

        let r4 = sess.handle_key(KeyCommand::Enter);
        assert_eq!(r4.committed.as_deref(), Some("テ"));
        assert_eq!(r4.state, SessionState::Idle);

        sess.handle_key(KeyCommand::Char('n'));
        let rn = sess.handle_key(KeyCommand::Space);
        assert_eq!(rn.state, SessionState::Converting);
        assert_eq!(rn.preedit[0].text, "ン");
        assert_eq!(rn.candidates[0].surface, "ン");
        assert_eq!(rn.candidates[1].surface, "ん");
        let rn_commit = sess.handle_key(KeyCommand::Enter);
        assert_eq!(rn_commit.committed.as_deref(), Some("ン"));
    }

    #[test]
    fn test_instant_transform_shortcuts_f6_to_f10_and_ctrl_jkl() {
        let mut sess = InputSession::new();
        for ch in "konpyu-ta".chars() {
            sess.handle_key(KeyCommand::Char(ch));
        }
        let r_f7 = sess.handle_key(KeyCommand::F7);
        assert_eq!(r_f7.preedit[0].text, "コンピュータ");

        let r_f6 = sess.handle_key(KeyCommand::F6);
        assert_eq!(r_f6.preedit[0].text, "こんぴゅーた");

        let r_f8 = sess.handle_key(KeyCommand::F8);
        assert_eq!(r_f8.preedit[0].text, "ｺﾝﾋﾟｭｰﾀ");

        let r_f9 = sess.handle_key(KeyCommand::F9);
        assert_eq!(r_f9.preedit[0].text, "ｋｏｎｐｙｕ－ｔａ");

        let r_f10 = sess.handle_key(KeyCommand::F10);
        assert_eq!(r_f10.preedit[0].text, "konpyu-ta");

        let r_ctrl_k = sess.handle_key(KeyCommand::CtrlK);
        assert_eq!(r_ctrl_k.preedit[0].text, "コンピュータ");

        let r_ctrl_j = sess.handle_key(KeyCommand::CtrlJ);
        assert_eq!(r_ctrl_j.preedit[0].text, "こんぴゅーた");

        let r_ctrl_l = sess.handle_key(KeyCommand::CtrlL);
        assert_eq!(r_ctrl_l.preedit[0].text, "konpyu-ta");

        let r_shift_space = sess.handle_key(KeyCommand::ShiftSpace);
        assert_eq!(r_shift_space.preedit[0].text, "コンピュータ");
    }

    #[test]
    fn test_session_candidate_cycling_and_reverse() {
        let mut sess = InputSession::new();
        sess.handle_key(KeyCommand::Char('k'));
        sess.handle_key(KeyCommand::Char('a'));

        let r0 = sess.handle_key(KeyCommand::Space);
        let total = r0.candidates.len();
        assert!(total >= 5);
        assert_eq!(r0.selected_candidate, 0);
        assert_eq!(r0.preedit[0].text, "カ");

        let r1 = sess.handle_key(KeyCommand::Space);
        assert_eq!(r1.selected_candidate, 1);
        assert_eq!(r1.preedit[0].text, "か");

        let r2 = sess.handle_key(KeyCommand::Tab);
        assert_eq!(r2.selected_candidate, 2);

        let r3 = sess.handle_key(KeyCommand::Down);
        assert_eq!(r3.selected_candidate, 3);

        let r2_back = sess.handle_key(KeyCommand::Up);
        assert_eq!(r2_back.selected_candidate, 2);

        let r1_back = sess.handle_key(KeyCommand::ShiftTab);
        assert_eq!(r1_back.selected_candidate, 1);

        sess.handle_key(KeyCommand::ShiftTab);
        let r_wrap = sess.handle_key(KeyCommand::ShiftTab);
        assert_eq!(r_wrap.selected_candidate, total - 1);

        let r_wrap_fwd = sess.handle_key(KeyCommand::Space);
        assert_eq!(r_wrap_fwd.selected_candidate, 0);
    }

    #[test]
    fn test_session_multi_segment_navigation_and_selection() {
        let mut sess = InputSession::new();
        for ch in "hashiwohajikaraaruku".chars() {
            sess.handle_key(KeyCommand::Char(ch));
        }
        let r = sess.handle_key(KeyCommand::Space);
        assert_eq!(r.state, SessionState::Converting);
        assert_eq!(r.preedit.len(), 3);
        assert!(r.preedit[0].highlighted);
        assert!(!r.preedit[1].highlighted);
        assert!(!r.preedit[2].highlighted);

        let r_right = sess.handle_key(KeyCommand::Right);
        assert!(!r_right.preedit[0].highlighted);
        assert!(r_right.preedit[1].highlighted);

        let r_left = sess.handle_key(KeyCommand::Left);
        assert!(r_left.preedit[0].highlighted);

        let r_wrap_left = sess.handle_key(KeyCommand::Left);
        assert!(r_wrap_left.preedit[2].highlighted);

        let r_wrap_right = sess.handle_key(KeyCommand::Right);
        assert!(r_wrap_right.preedit[0].highlighted);

        let r_sel0 = sess.handle_key(KeyCommand::SelectCandidate(0));
        assert_eq!(r_sel0.state, SessionState::Converting);
        assert!(r_sel0.preedit[1].highlighted);

        let r_sel1 = sess.handle_key(KeyCommand::SelectCandidate(0));
        assert_eq!(r_sel1.state, SessionState::Converting);
        assert!(r_sel1.preedit[2].highlighted);

        let r_sel2 = sess.handle_key(KeyCommand::SelectCandidate(0));
        assert_eq!(r_sel2.state, SessionState::Idle);
        assert_eq!(r_sel2.committed.as_deref(), Some("橋を端から歩く"));
    }

    #[test]
    fn test_session_segment_resizing_shift_left_right() {
        let mut sess = InputSession::new();
        for ch in "kyouhaamegafutteiru".chars() {
            sess.handle_key(KeyCommand::Char(ch));
        }
        let r0 = sess.handle_key(KeyCommand::Space);
        assert!(r0.preedit.len() >= 2);
        let initial_seg0_text = r0.preedit[0].text.clone();

        let r_shrink = sess.handle_key(KeyCommand::ShiftLeft);
        assert_ne!(r_shrink.preedit[0].text, initial_seg0_text);

        for _ in 0..10 {
            sess.handle_key(KeyCommand::ShiftLeft);
        }
        let r_min = sess.snapshot(true);
        assert!(!r_min.preedit.is_empty());

        let r_grow = sess.handle_key(KeyCommand::ShiftRight);
        assert!(!r_grow.preedit.is_empty());
    }

    #[test]
    fn test_session_smart_backspace_and_escape() {
        let mut sess = InputSession::new();
        for ch in "nihongo".chars() {
            sess.handle_key(KeyCommand::Char(ch));
        }
        assert_eq!(sess.snapshot(true).preedit[0].text, "にほんご");

        sess.handle_key(KeyCommand::Space);
        assert_eq!(sess.state(), SessionState::Converting);

        let r_bs_conv = sess.handle_key(KeyCommand::Backspace);
        assert_eq!(r_bs_conv.state, SessionState::Composing);
        assert_eq!(r_bs_conv.preedit[0].text, "にほんご");

        let r_bs1 = sess.handle_key(KeyCommand::Backspace);
        assert_eq!(r_bs1.preedit[0].text, "にほん");

        let r_bs2 = sess.handle_key(KeyCommand::Backspace);
        assert_eq!(r_bs2.preedit[0].text, "にほ");

        let r_bs3 = sess.handle_key(KeyCommand::Backspace);
        assert_eq!(r_bs3.preedit[0].text, "に");

        let r_bs4 = sess.handle_key(KeyCommand::Backspace);
        assert_eq!(r_bs4.state, SessionState::Idle);
        assert!(r_bs4.preedit.is_empty());

        for ch in "watashihalinux".chars() {
            sess.handle_key(KeyCommand::Char(ch));
        }
        let r_tech_bs = sess.handle_key(KeyCommand::Backspace);
        assert_eq!(r_tech_bs.preedit[0].text, "わたしは");

        let r_esc = sess.handle_key(KeyCommand::Escape);
        assert_eq!(r_esc.state, SessionState::Idle);
    }

    #[test]
    fn test_session_auto_commit_on_new_char() {
        let mut sess = InputSession::new();
        for ch in "neko".chars() {
            sess.handle_key(KeyCommand::Char(ch));
        }
        let r_conv = sess.handle_key(KeyCommand::Space);
        assert_eq!(r_conv.preedit[0].text, "猫");

        let r_next = sess.handle_key(KeyCommand::Char('a'));
        assert_eq!(r_next.committed.as_deref(), Some("猫"));
        assert_eq!(r_next.state, SessionState::Composing);
        assert_eq!(r_next.preedit[0].text, "あ");
    }

    #[test]
    fn test_romaji_hepburn_kunrei_sokuon_nasal_and_punctuation() {
        assert_eq!(
            romaji_to_hiragana("shisuchitutsuhufujizi"),
            "しすちつつふふじじ"
        );
        assert_eq!(
            romaji_to_hiragana("syashusyotyachutyo"),
            "しゃしゅしょちゃちゅちょ"
        );
        assert_eq!(romaji_to_hiragana("gakkou"), "がっこう");
        assert_eq!(romaji_to_hiragana("kitte"), "きって");
        assert_eq!(romaji_to_hiragana("kappa"), "かっぱ");
        assert_eq!(romaji_to_hiragana("matcha"), "まっちゃ");
        assert_eq!(romaji_to_hiragana("ltsuxtu"), "っっ");
        assert_eq!(romaji_to_hiragana("しんぶん"), "しんぶん");
        assert_eq!(romaji_to_hiragana("shinbun"), "しんぶん");
        assert_eq!(romaji_to_hiragana("kinyuu"), "きにゅう");
        assert_eq!(romaji_to_hiragana("kin'yuu"), "きんゆう");
        assert_eq!(romaji_to_hiragana("kinnyuu"), "きんゆう");
        assert_eq!(romaji_to_hiragana(".,-[]/?!"), "。、ー「」／？！");

        let stream_pending = romaji_to_hiragana_stream("kan", false);
        assert_eq!(stream_pending.converted, "か");
        assert_eq!(stream_pending.pending, "n");

        let stream_flushed = romaji_to_hiragana_stream("kan", true);
        assert_eq!(stream_flushed.converted, "かん");
        assert_eq!(stream_flushed.pending, "");
    }

    #[test]
    fn test_embedded_tech_terms_and_case_insensitivity() {
        let conv = Converter::new();
        let res = conv.convert_romaji("linuxtowaylandtohyprland");
        assert_eq!(res.surface(), "LinuxとWaylandとHyprland");

        let res2 = conv.convert_romaji("githubtodockertorust");
        assert_eq!(res2.surface(), "GitHubとDockerとRust");
    }

    #[test]
    fn test_tech_terms_need_english_spelling() {
        let conv = Converter::new();
        assert_eq!(conv.convert_romaji("rasuto").surface(), "ラスト");
        assert_eq!(conv.convert_romaji("rasutoshi-n").surface(), "ラストシーン");
        assert_eq!(conv.convert_romaji("irasuto").surface(), "イラスト");
        assert_eq!(conv.convert_romaji("ka-go").surface(), "カーゴ");
        assert_eq!(conv.convert_romaji("kuro-mu").surface(), "クローム");
        let rasuto = conv.convert_romaji("rasuto");
        assert!(rasuto.segments[0]
            .candidates
            .iter()
            .any(|c| c.surface == "Rust"));

        assert_eq!(conv.convert_romaji("rust").surface(), "Rust");
        assert_eq!(conv.convert_romaji("cargo").surface(), "Cargo");
        assert_eq!(conv.convert_romaji("chrome").surface(), "Chrome");
    }

    #[test]
    fn test_shift_letters_stay_as_typed() {
        let mut sess = InputSession::new();
        for ch in "iPhone".chars() {
            sess.handle_key(KeyCommand::Char(ch));
        }
        assert_eq!(sess.snapshot(true).preedit[0].text, "いPhone");
        let r = sess.handle_key(KeyCommand::Space);
        let surface: String = r.preedit.iter().map(|p| p.text.as_str()).collect();
        assert!(surface.ends_with("Phone"), "{surface}");
        sess.handle_key(KeyCommand::Escape);
        let bs = sess.handle_key(KeyCommand::Backspace);
        assert_eq!(bs.preedit[0].text, "いPhon");
        sess.handle_key(KeyCommand::Escape);

        for ch in "kanP".chars() {
            sess.handle_key(KeyCommand::Char(ch));
        }
        assert_eq!(sess.snapshot(true).preedit[0].text, "かんP");
    }

    #[test]
    fn test_session_digits_and_counters() {
        let mut sess = InputSession::new();
        for ch in "3ji".chars() {
            sess.handle_key(KeyCommand::Char(ch));
        }
        sess.handle_key(KeyCommand::Space);
        let r = sess.handle_key(KeyCommand::Enter);
        assert_eq!(r.committed.as_deref(), Some("3時"));
    }

    #[test]
    fn test_given_names_are_offered_and_one_pick_is_learned() {
        let lex = Lexicon::global();
        for (reading, name) in [
            ("たくみ", "拓海"),
            ("そうた", "颯太"),
            ("はると", "陽翔"),
            ("ゆうと", "悠斗"),
        ] {
            assert!(
                lex.lookup(reading).iter().any(|e| e.surface == name),
                "{name} missing for {reading}"
            );
        }

        fn convert(sess: &mut InputSession, romaji: &str) -> crate::session::SessionResponse {
            for ch in romaji.chars() {
                sess.handle_key(KeyCommand::Char(ch));
            }
            sess.handle_key(KeyCommand::Space)
        }

        let mut sess = InputSession::new();
        let r = convert(&mut sess, "takumi");
        assert_ne!(r.candidates[0].surface, "拓海");
        let idx = r
            .candidates
            .iter()
            .position(|c| c.surface == "拓海")
            .expect("拓海 is a candidate for たくみ");
        assert!(idx < 9, "拓海 should be on the first page, found at {idx}");
        let r = sess.handle_key(KeyCommand::SelectCandidate(idx));
        assert_eq!(r.committed.as_deref(), Some("拓海"));

        let r = convert(&mut sess, "takumi");
        assert_eq!(r.candidates[0].surface, "拓海");
        sess.handle_key(KeyCommand::Enter);
        let r = convert(&mut sess, "takumisan");
        assert!(r
            .preedit
            .iter()
            .map(|p| p.text.as_str())
            .collect::<String>()
            .starts_with("拓海"));
        sess.handle_key(KeyCommand::Enter);
        let r = convert(&mut sess, "watashinonamaehatakumidesu");
        let text: String = r.preedit.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(text, "私の名前は拓海です");

        let mut hist = UserHistory::default();
        hist.record_segment("きしゃで", "汽車で");
        assert!(hist.selection_bonus("きしゃ", "汽車") < 0);
        assert!(hist.selection_bonus("きしゃで", "汽車で") < 0);
        hist.record_segment("これは", "これは");
        assert_eq!(hist.selections.get(""), None);
    }

    #[test]
    fn test_kana_and_romaji_forms_come_last_in_candidates() {
        let conv = Converter::isolated();
        let res = conv.convert_romaji("konnnichiha");
        let cands = &res.segments[0].candidates;
        let first_form = cands
            .iter()
            .position(|c| c.label == "半角カタカナ")
            .expect("half-width katakana offered");
        assert!(cands[first_form..].iter().all(|c| {
            matches!(
                c.label.as_str(),
                "カタカナ" | "ひらがな" | "半角カタカナ" | "英数" | "全角英数"
            )
        }));
        let kyou = cands
            .iter()
            .position(|c| c.surface == "今日は")
            .expect("今日は offered");
        assert!(kyou < first_form);
    }

    #[test]
    fn test_restored_dictionary_words_are_offered() {
        let conv = Converter::isolated();
        let wara = conv.convert_romaji("wara");
        assert_eq!(wara.segments[0].candidates[0].surface, "笑");

        for (romaji, surface) in [
            ("gyouza", "餃子"),
            ("kata", "肩"),
            ("shita", "舌"),
            ("zeitaku", "贅沢"),
            ("kyuukyo", "急遽"),
            ("tsubuyaku", "呟く"),
            ("kayui", "痒い"),
            ("mikan", "蜜柑"),
            ("inai", "以内"),
            ("moushiwakenai", "申し訳ない"),
        ] {
            let res = conv.convert_romaji(romaji);
            assert!(
                res.segments.len() == 1
                    && res.segments[0]
                        .candidates
                        .iter()
                        .any(|c| c.surface == surface),
                "{} should offer {}",
                romaji,
                surface
            );
        }
    }

    #[test]
    fn test_noun_followed_by_aru_or_gozaimasen() {
        let conv = Converter::isolated();
        for (romaji, expected) in [
            ("mondaiarimasen", "問題ありません"),
            ("shikataarimasen", "仕方ありません"),
            ("moushiwakearimasen", "申し訳ありません"),
            ("moushiwakegozaimasen", "申し訳ございません"),
            ("mondaiaru", "問題ある"),
            ("wanchannaru", "ワンチャンある"),
        ] {
            assert_eq!(conv.convert_romaji(romaji).surface(), expected);
        }
    }

    #[test]
    fn test_adjective_sou_and_sugiru_forms() {
        let conv = Converter::isolated();
        for (romaji, expected) in [
            ("tanoshisou", "楽しそう"),
            ("oishisou", "美味しそう"),
            ("muzukashisou", "難しそう"),
            ("yosasou", "良さそう"),
            ("tanoshisouna", "楽しそうな"),
            ("genkisouna", "元気そうな"),
            ("tanoshisugiru", "楽しすぎる"),
            ("emosugitenaita", "エモすぎて泣いた"),
        ] {
            assert_eq!(conv.convert_romaji(romaji).surface(), expected);
        }
        // A derived form never pushes out the word that owns the reading.
        assert_eq!(conv.convert_romaji("kawaisou").surface(), "可哀想");
    }

    #[test]
    fn test_passive_and_causative_forms() {
        let conv = Converter::isolated();
        for (romaji, expected) in [
            ("torareta", "取られた"),
            ("iwareta", "言われた"),
            ("shikarareta", "叱られた"),
            ("uragirareta", "裏切られた"),
            ("shinjirarenai", "信じられない"),
            ("torareteshimatta", "取られてしまった"),
            ("kidokusuru-sareta", "既読スルーされた"),
            ("benkyousaserareta", "勉強させられた"),
            ("tabesaseta", "食べさせた"),
            ("matasetesumimasen", "待たせてすみません"),
            ("saseteitadakimasu", "させていただきます"),
        ] {
            assert_eq!(conv.convert_romaji(romaji).surface(), expected);
        }
        // Whole verbs ending in れ/せ stay whole: not 突か+れて, 沸か+れそう, 会わ+せる.
        for (romaji, expected) in [
            ("tsukareta", "疲れた"),
            ("tsukarete", "疲れて"),
            ("wakaresou", "分かれそう"),
            ("awaseru", "合わせる"),
        ] {
            assert_eq!(conv.convert_romaji(romaji).surface(), expected);
        }
    }

    #[test]
    fn test_verb_and_na_adjective_sou_forms() {
        let conv = Converter::isolated();
        for (romaji, expected) in [
            ("ochisouninatta", "落ちそうになった"),
            ("furisounasora", "降りそうな空"),
            ("dekisouninai", "できそうにない"),
            ("shizukasouni", "静かそうに"),
            ("genkisouni", "元気そうに"),
            // Nouns read そう stay nouns.
            ("kaisou", "階層"),
            ("hassouni", "発送に"),
            ("shouhinnohassouni", "商品の発送に"),
        ] {
            assert_eq!(conv.convert_romaji(romaji).surface(), expected);
        }
    }

    #[test]
    fn test_nn_typist_keeps_n_before_vowel() {
        assert!(spells_n_as_nn("itibannannteisiteiru"));
        assert!(spells_n_as_nn("kenn"));
        assert!(!spells_n_as_nn("minna"));
        assert!(!spells_n_as_nn("shinnyuu"));

        let conv = Converter::isolated();
        // "annte" shows nn means ん, so "bannann" is ばんあん, not ばんなん (一番何呈).
        assert_eq!(
            conv.convert_romaji("itibannannteisiteiru").surface(),
            "一番安定している"
        );
        // Typists who write ん as a single n still get ん+vowel repaired.
        assert_eq!(conv.convert_romaji("minna").surface(), "みんな");
        assert_eq!(conv.convert_romaji("annai").surface(), "案内");
    }

    #[test]
    fn test_na_adjective_forms_and_amount_suffix() {
        let conv = Converter::isolated();
        for (romaji, expected) in [
            ("kakujitsuniugoku", "確実に動く"),
            ("shinchounihakobu", "慎重に運ぶ"),
            ("osharenamisedesu", "おしゃれな店です"),
            ("3mannenntikakutotakaikedo", "3万円近くと高いけど"),
            ("ichijikanchikakukakatta", "一時間近くかかった"),
            // A rare reading gets no forms: 下手 read したて doesn't split 仕立て直し.
            ("shitatenaoshi", "仕立て直し"),
            ("ikinikuku", "行きにくく"),
        ] {
            assert_eq!(conv.convert_romaji(romaji).surface(), expected);
        }
    }

    #[test]
    fn test_tech_terms() {
        let conv = Converter::isolated();
        for (romaji, expected) in [
            ("tyuukeiki", "中継器"),
            ("oyakitokoki", "親機と子機"),
            ("hikarikaisen", "光回線"),
            ("joutyouka", "冗長化"),
            ("shikiichi", "閾値"),
            ("modorichi", "戻り値"),
            ("nidankaininshou", "二段階認証"),
            ("zenkaku", "全角"),
        ] {
            assert_eq!(conv.convert_romaji(romaji).surface(), expected);
        }
        let relay = conv.convert_romaji("tyuukeiki");
        assert!(relay.segments[0]
            .candidates
            .iter()
            .any(|c| c.surface == "中継機"));
    }

    #[test]
    fn test_words_are_not_split_into_scraps() {
        let conv = Converter::isolated();
        for (romaji, expected) in [
            // A unit needs a number before it: not 回+周, 相+枚.
            ("kaishuu", "回収"),
            ("aimai", "曖昧"),
            ("nijuugobyou", "二十五秒"),
            // 第 and 約 count something: not 第+成功, 約+割.
            ("daiseikou", "大成功"),
            ("yakuwari", "役割"),
            // A collocation for 橋の端 must not fire on 橋 read きょう.
            ("kyounohanashi", "今日の話"),
            ("kyouikuyo", "今日行くよ"),
        ] {
            assert_eq!(conv.convert_romaji(romaji).surface(), expected);
        }
    }

    #[test]
    fn test_casual_grammar() {
        let conv = Converter::isolated();
        for (romaji, expected) in [
            ("itteru", "言ってる"),
            ("kikeyo", "聞けよ"),
            ("tabeyou", "食べよう"),
            ("benkyoushinakya", "勉強しなきゃ"),
            ("ittekimasu", "行ってきます"),
            ("onakasuita", "お腹空いた"),
            ("gohantabetai", "ご飯食べたい"),
            ("ashitamadenishiage", "明日までに仕上げ"),
            ("toukyoukaranotegami", "東京からの手紙"),
            ("kihontekinakangae", "基本的な考え"),
            ("jikangaarebaiku", "時間があれば行く"),
            ("tabetakereba", "食べたければ"),
            ("mondaiganaikakakuninshite", "問題がないか確認して"),
            ("sorehakinishinaihougaii", "それは気にしないほうがいい"),
            ("nankasaikinsamui", "なんか最近寒い"),
        ] {
            assert_eq!(conv.convert_romaji(romaji).surface(), expected);
        }
    }

    #[test]
    fn test_foreign_and_stretched_sounds_stay_whole() {
        let conv = Converter::isolated();
        // ゔぁ and てぃ only occur in loanwords and names: one katakana word.
        assert_eq!(
            conv.convert_romaji("varenthina").surface(),
            "ヴァレンティナ"
        );
        assert_eq!(
            conv.convert_romaji("varenthi-nasan").surface(),
            "ヴァレンティーナさん"
        );
        // A small vowel that stretches the one before it stays kana.
        assert_eq!(conv.convert_romaji("sugoxoi").surface(), "すごぉい");
        assert_eq!(conv.convert_romaji("nexekiite").surface(), "ねぇ聞いて");
        // Kana before the foreign sound that make a word of their own stay outside.
        assert_eq!(
            conv.convert_romaji("syeahausunouxifi").surface(),
            "シェアハウスのウィフィ"
        );
    }

    #[test]
    fn test_kana_numbers_lose_to_words() {
        let conv = Converter::isolated();
        // A word wins over a number with the same reading.
        for (romaji, expected) in [
            ("kyuuen", "救援"),
            ("gokai", "誤解"),
            ("sanpo", "散歩"),
            ("sansei", "賛成"),
            ("nihon", "日本"),
            ("niwa", "庭"),
            ("kyuuri", "きゅうり"),
            ("kagiri", "限り"),
        ] {
            assert_eq!(conv.convert_romaji(romaji).surface(), expected);
        }
        // Numbers, dates and clock times still come out whole.
        for (romaji, expected) in [
            ("sannin", "三人"),
            ("gofunmatte", "五分待って"),
            ("kyuusennen", "九千円"),
            ("gogatsunijuugonichi", "五月二十五日"),
            ("nisennijuurokunengogatsu", "二千二十六年五月"),
            ("sangatsuhatsuka", "三月二十日"),
            ("kaigihasanjikaradesu", "会議は三時からです"),
            ("nijiniaou", "二時に会おう"),
            ("nankaikayatteiru", "何回かやっている"),
        ] {
            assert_eq!(conv.convert_romaji(romaji).surface(), expected);
        }
    }

    #[test]
    fn test_spelling_choices() {
        let conv = Converter::isolated();
        for (romaji, expected) in [
            // The honorific prefix is written in kana.
            ("goiken", "ご意見"),
            ("gosiji", "ご指示"),
            ("karada", "体"),
            ("buffe", "ブッフェ"),
            ("irinakaeki", "いりなか駅"),
            ("hosyutekinamenmoarune", "保守的な面もあるね"),
            ("atuikara", "暑いから"),
            ("mataaou", "また会おう"),
        ] {
            assert_eq!(conv.convert_romaji(romaji).surface(), expected);
        }
    }

    #[test]
    fn test_particle_context_picks_the_verb() {
        let conv = Converter::isolated();
        for (romaji, expected) in [
            ("reizoukonihaitteru", "冷蔵庫に入ってる"),
            ("karenihaittenai", "彼には言ってない"),
            ("ekinituitaraosiete", "駅に着いたら教えて"),
            ("nemurinituku", "眠りにつく"),
            ("hisasiburiniaeteuresikatta", "久しぶりに会えて嬉しかった"),
            ("aeteiwanakatta", "あえて言わなかった"),
            ("osakenomeru", "お酒飲める"),
            ("mataaerutoiine", "また会えるといいね"),
            ("kanjigayomenai", "漢字が読めない"),
            ("hagaitai", "歯が痛い"),
            ("igaitai", "胃が痛い"),
            ("kinisinaidene", "気にしないでね"),
        ] {
            assert_eq!(conv.convert_romaji(romaji).surface(), expected);
        }
    }

    #[test]
    fn test_determiner_alone_converts() {
        let conv = Converter::isolated();
        for (romaji, expected) in [
            ("kono", "この"),
            ("kireina", "綺麗な"),
            ("ookina", "大きな"),
        ] {
            assert_eq!(conv.convert_romaji(romaji).surface(), expected);
        }
    }

    #[test]
    fn test_www_is_laughter_not_sokuon() {
        assert_eq!(romaji_to_hiragana("www"), "ｗｗｗ");
        assert_eq!(romaji_to_hiragana("kusaww"), "くさｗｗ");
        assert_eq!(romaji_to_hiragana("ww."), "ｗｗ。");
        assert_eq!(romaji_to_hiragana("wwa"), "っわ");
        // While typing, two w may still be っ before a vowel.
        let typing = romaji_to_hiragana_stream("ww", false);
        assert_eq!(
            (typing.converted.as_str(), typing.pending.as_str()),
            ("っ", "w")
        );

        let conv = Converter::isolated();
        assert_eq!(
            conv.convert_romaji("tanoshikattawww").surface(),
            "楽しかったｗｗｗ"
        );
        let www = conv.convert_romaji("www");
        assert_eq!(www.surface(), "ｗｗｗ");
        assert!(www.segments[0]
            .candidates
            .iter()
            .any(|c| c.surface == "www"));
    }

    #[test]
    fn test_internet_words() {
        let conv = Converter::isolated();
        for (romaji, expected) in [
            ("gacha", "ガチャ"),
            ("oshigatoutoi", "推しが尊い"),
            ("oshishikakatan", "推ししか勝たん"),
            ("bazuttatsui-to", "バズったツイート"),
            ("guguttekudasai", "ググってください"),
            ("kidokusuru-sareta", "既読スルーされた"),
            ("chuunibyou", "中二病"),
            ("kakkowara", "（笑）"),
            ("zettosedai", "Z世代"),
        ] {
            assert_eq!(conv.convert_romaji(romaji).surface(), expected);
        }
        // On a reading shared with an ordinary word, the ordinary word stays first.
        let ikiru = conv.convert_romaji("ikiru");
        assert_eq!(ikiru.surface(), "生きる");
        assert!(ikiru.segments[0]
            .candidates
            .iter()
            .any(|c| c.surface == "イキる"));
    }

    #[test]
    fn test_romaji_c_q_rows_and_z_symbols() {
        assert_eq!(romaji_to_hiragana("cacicuceco"), "かしくせこ");
        assert_eq!(romaji_to_hiragana("qaqiquqeqo"), "くぁくぃくくぇくぉ");
        assert_eq!(romaji_to_hiragana("wyiwye"), "ゐゑ");
        assert_eq!(romaji_to_hiragana("zhzjzkzl"), "←↓↑→");
        assert_eq!(romaji_to_hiragana("z-z.z,z/z[z]"), "〜…‥・『』");
        assert_eq!(romaji_to_hiragana("kocchi"), "こっち");
        assert_eq!(romaji_to_hiragana("zenzen"), "ぜんぜん");
    }

    #[test]
    fn test_typo_recovery_and_long_vowel_variants() {
        let conv = Converter::new();
        assert_eq!(conv.convert_romaji("pasukon").surface(), "パソコン");
        assert_eq!(conv.convert_romaji("kareeraisu").surface(), "カレーライス");
        assert_eq!(conv.convert_romaji("koohii").surface(), "コーヒー");
        assert_eq!(conv.convert_romaji("raamen").surface(), "ラーメン");
        assert_eq!(conv.convert_romaji("konpyuuta").surface(), "コンピュータ");
    }

    #[test]
    fn test_greetings_and_extended_80k_vocabulary() {
        let conv = Converter::new();
        assert_eq!(conv.convert_romaji("konnnitiwa").surface(), "こんにちは");
        assert_eq!(conv.convert_romaji("konnnitiha").surface(), "こんにちは");
        assert_eq!(conv.convert_romaji("konnitiwa").surface(), "こんにちは");
        assert_eq!(conv.convert_romaji("konnitiha").surface(), "こんにちは");
        assert_eq!(conv.convert_romaji("konnichiwa").surface(), "こんにちは");
        assert_eq!(conv.convert_romaji("konnichiha").surface(), "こんにちは");
        assert_eq!(conv.convert_romaji("konbanwa").surface(), "こんばんは");
        assert_eq!(conv.convert_romaji("konbanha").surface(), "こんばんは");
        assert_eq!(
            conv.convert_romaji("ohayougozaimasu").surface(),
            "おはようございます"
        );
        assert_eq!(
            conv.convert_romaji("arigatougozaimasu").surface(),
            "ありがとうございます"
        );
        assert_eq!(conv.convert_romaji("sumimasen").surface(), "すみません");
        assert_eq!(conv.convert_romaji("suimasen").surface(), "すみません");
        assert_eq!(
            conv.convert_romaji("otsukaresamadesu").surface(),
            "お疲れ様です"
        );
        assert_eq!(
            conv.convert_romaji("yoroshikuonegaiitashimasu").surface(),
            "よろしくお願い致します"
        );
        assert_eq!(conv.convert_romaji("minna").surface(), "みんな");
        assert_eq!(conv.convert_romaji("konna").surface(), "こんな");
        assert_eq!(conv.convert_romaji("annai").surface(), "案内");
        assert_eq!(conv.convert_romaji("shinkansen").surface(), "新幹線");
        assert_eq!(conv.convert_romaji("reizouko").surface(), "冷蔵庫");
        assert_eq!(
            conv.convert_romaji("onakagasuita").surface(),
            "お腹が空いた"
        );
        assert_eq!(
            conv.convert_romaji("itumoarigatougozaimasu").surface(),
            "いつもありがとうございます"
        );
        assert_eq!(conv.convert_romaji("wakaranai").surface(), "わからない");
        assert_eq!(
            conv.convert_romaji("iroironakotowokangaeru").surface(),
            "いろいろなことを考える"
        );
        assert_eq!(
            conv.convert_romaji("sumimasengaosietekudasai").surface(),
            "すみませんが教えてください"
        );
        assert_eq!(
            conv.convert_romaji("ko-hi-wonomitai").surface(),
            "コーヒーを飲みたい"
        );
        assert_eq!(conv.convert_romaji("kisya").surface(), "記者");
        assert_eq!(
            conv.convert_romaji("2026nen10gatsu31nichi").surface(),
            "2026年10月31日"
        );
        assert_eq!(conv.convert_romaji("3ji30pun").surface(), "3時30分");
        assert_eq!(conv.convert_romaji("2ri").surface(), "2人");
        assert_eq!(conv.convert_romaji("1000en").surface(), "1000円");
        assert_eq!(
            conv.convert_romaji("darekaimasuka?").surface(),
            "誰かいますか？"
        );
        assert_eq!(conv.convert_romaji("yajirushi").surface(), "→");
        assert_eq!(conv.convert_romaji("onpu").surface(), "♪");
        let kyou = conv.convert_romaji("kyou");
        assert!(kyou.segments[0]
            .candidates
            .iter()
            .any(|c| c.label == "日付" && c.surface.contains('年')));
    }

    #[test]
    fn test_lexicon_integrity_all_readings_valid() {
        let lex = Lexicon::global();
        let mut count = 0;
        for reading in lex.readings() {
            count += 1;
            assert!(!reading.is_empty());
            for ch in reading.chars() {
                let valid = is_hiragana_char(ch)
                    || matches!(
                        ch,
                        '、' | '。' | '・' | '「' | '」' | '？' | '！' | '／' | '/'
                    );
                assert!(
                    valid,
                    "Invalid character '{}' in lexicon reading '{}'",
                    ch, reading
                );
            }
            let entries = lex.lookup(reading);
            assert!(!entries.is_empty());
            for entry in entries {
                for forbidden in ['學', '國', '體', '會', '惡', '縣', '與', '懿'] {
                    assert!(!entry.surface.contains(forbidden));
                }
            }
            for w in entries.windows(2) {
                assert!(w[0].cost <= w[1].cost);
            }
        }
        assert!(count > 1000);
    }

    #[test]
    fn test_user_history_learning_and_single_mora_hijack_protection() {
        let mut conv = Converter::new();
        for _ in 0..10 {
            conv.history_mut().record_selection("て", "手");
            conv.history_mut().record_selection("て", "テーブル");
        }
        assert_eq!(conv.history().selection_bonus("て", "手"), 0);
        assert_eq!(conv.history().selection_bonus("て", "テーブル"), 0);
        let single_res = conv.convert_hiragana("て", Some("te"));
        assert_eq!(single_res.segments[0].candidates[0].surface, "テ");

        for _ in 0..5 {
            conv.history_mut().record_selection("きしゃ", "汽車");
        }
        assert!(conv.history().selection_bonus("きしゃ", "汽車") < 0);

        let tmp_dir = std::env::temp_dir().join(format!("jime_test_{}", std::process::id()));
        let hist_file = tmp_dir.join("history.json");
        let dict_file = tmp_dir.join("dictionary.toml");

        let mut hist = UserHistory::default();
        hist.record_selection("へんかん", "変換");
        hist.custom_words.push(crate::history::CustomWord {
            reading: "じめ".to_string(),
            surface: "JIME".to_string(),
            pos: "proper".to_string(),
        });
        hist.save_history_to(Some(&hist_file));
        hist.save_dict_to(Some(&dict_file));

        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&hist_file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        let loaded = UserHistory::load_from_paths(Some(&hist_file), Some(&dict_file));
        assert!(loaded.selection_bonus("へんかん", "変換") < 0);
        let custom = loaded.custom_entries_for("じめ");
        assert_eq!(custom.len(), 1);
        assert_eq!(custom[0].surface, "JIME");

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_history_learns_only_what_the_user_chose() {
        fn type_and_convert(sess: &mut InputSession, romaji: &str) -> String {
            for ch in romaji.chars() {
                sess.handle_key(KeyCommand::Char(ch));
            }
            let r = sess.handle_key(KeyCommand::Space);
            r.preedit.iter().map(|p| p.text.as_str()).collect()
        }

        // Accepting JIME's suggestion teaches nothing: however often 今日は is typed,
        // 今日 gets no cheaper and 教会 is not split into 今日+会.
        let mut sess = InputSession::new();
        for _ in 0..12 {
            assert_eq!(type_and_convert(&mut sess, "kyouha"), "今日は");
            sess.handle_key(KeyCommand::Enter);
        }
        assert!(sess.converter().history().selections.is_empty());
        assert_eq!(type_and_convert(&mut sess, "kyoukainiiku"), "教会に行く");
        sess.handle_key(KeyCommand::Enter);

        // Picking another candidate does: 汽車 for きしゃ, once.
        let r = {
            for ch in "kisha".chars() {
                sess.handle_key(KeyCommand::Char(ch));
            }
            sess.handle_key(KeyCommand::Space)
        };
        assert_ne!(r.candidates[0].surface, "汽車");
        let idx = r
            .candidates
            .iter()
            .position(|c| c.surface == "汽車")
            .expect("汽車 is a candidate for きしゃ");
        sess.handle_key(KeyCommand::SelectCandidate(idx));
        assert_eq!(sess.converter().history().selections["きしゃ"]["汽車"], 1);
        assert_eq!(type_and_convert(&mut sess, "kisha"), "汽車");
        sess.handle_key(KeyCommand::Enter);
        // Taking it as the suggestion afterwards is not another pick.
        assert_eq!(sess.converter().history().selections["きしゃ"]["汽車"], 1);

        // A segment the user resized is their choice too.
        let mut sess = InputSession::new();
        type_and_convert(&mut sess, "kyouhaame");
        sess.handle_key(KeyCommand::ShiftLeft);
        sess.handle_key(KeyCommand::Enter);
        assert!(sess.converter().history().selections.contains_key("きょう"));

        // So is a forced katakana form.
        let mut sess = InputSession::new();
        for ch in "tesuto".chars() {
            sess.handle_key(KeyCommand::Char(ch));
        }
        sess.handle_key(KeyCommand::F7);
        sess.handle_key(KeyCommand::Enter);
        assert_eq!(sess.converter().history().selections["てすと"]["テスト"], 1);
    }

    #[test]
    fn test_a_pick_comes_first_for_its_segment_and_context_decides_the_rest() {
        let mut conv = Converter::new();
        let convert = |conv: &Converter, kana: &str| conv.convert_hiragana(kana, None).surface();
        assert_eq!(convert(&conv, "あめ"), "雨");
        conv.history_mut().record_selection("あめ", "飴");
        // The same segment again gives what was picked for it.
        assert_eq!(convert(&conv, "あめ"), "飴");
        // In another segment the pick only tips the balance, and rain still falls.
        assert_eq!(convert(&conv, "あめがふっている"), "雨が降っている");
        // Picked for that segment too, it comes first there as well...
        conv.history_mut().record_segment("あめが", "飴が");
        let res = conv.convert_hiragana("あめがふっている", None);
        assert_eq!(res.surface(), "飴が降っている");
        assert_eq!(res.sentence_candidates[0], "飴が降っている");
        assert!(res.sentence_candidates[1..].contains(&"雨が降っている".to_string()));
        // ...until the other spelling is picked for it; then the words around decide.
        conv.history_mut().record_segment("あめが", "雨が");
        assert_eq!(convert(&conv, "あめがふっている"), "雨が降っている");

        // A pick doesn't make its word cheap enough to split longer words.
        conv.history_mut().record_selection("きょう", "京");
        assert_eq!(convert(&conv, "きょうかい"), "教会");
    }

    #[test]
    fn test_history_file_from_0_1_0_is_kept_but_not_used() {
        let dir = std::env::temp_dir().join(format!("jime_hist_v1_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("history.json");
        // 0.1.0 counted every committed segment under `selections`.
        std::fs::write(&file, r#"{"selections":{"きょう":{"今日":10}}}"#).unwrap();
        let mut hist = UserHistory::load_from_paths(Some(&file), None);
        assert!(hist.selections.is_empty());
        assert_eq!(hist.selection_bonus("きょう", "今日"), 0);
        assert_eq!(hist.selections_v1["きょう"]["今日"], 10);

        hist.record_selection("たくみ", "拓海");
        hist.save_history_to(Some(&file));
        let again = UserHistory::load_from_paths(Some(&file), None);
        assert_eq!(again.selections["たくみ"]["拓海"], 1);
        assert!(again.selection_bonus("たくみ", "拓海") < 0);
        assert_eq!(again.selections_v1["きょう"]["今日"], 10);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_history_store_shared_and_dictionary_reload() {
        use crate::history::HistoryStore;
        use std::sync::Arc;

        let dir = std::env::temp_dir().join(format!("jime_store_{}", std::process::id()));
        let hist_file = dir.join("history.json");
        let dict_file = dir.join("dictionary.toml");
        let store = Arc::new(HistoryStore::open(
            Some(hist_file.clone()),
            Some(dict_file.clone()),
        ));
        let mut a = Converter::with_history(store.clone());
        let b = Converter::with_history(store.clone());
        a.history_mut().record_selection("きしゃ", "汽車");
        assert!(b.history().selection_bonus("きしゃ", "汽車") < 0);
        store.save();
        let reopened = HistoryStore::open(Some(hist_file.clone()), None);
        assert!(reopened.lock().selection_bonus("きしゃ", "汽車") < 0);

        assert_ne!(b.convert_romaji("yamadatakumi").surface(), "TakumiYamada");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            &dict_file,
            "[[words]]\nreading = \"やまだたくみ\"\nsurface = \"TakumiYamada\"\npos = \"proper\"\n",
        )
        .unwrap();
        assert_eq!(b.convert_romaji("yamadatakumi").surface(), "TakumiYamada");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_eval_cases_read_an_optional_context() {
        let cases = parse_eval_cases("# comment\nあめ\t雨\nふる\t降る\t傘を\\n雨が\n\n");
        assert_eq!(cases.len(), 2);
        assert_eq!(
            (cases[0].input.as_str(), cases[0].context.as_str()),
            ("あめ", "")
        );
        assert_eq!(cases[1].expected, "降る");
        assert_eq!(cases[1].context, "傘を\n雨が");
    }

    #[test]
    fn test_ffi_c_abi_lifecycle_and_null_safety() {
        unsafe {
            assert!(!jime_session_process_key(ptr::null_mut(), b'a' as u32, 0));
            assert!(!jime_session_select_candidate(ptr::null_mut(), 0));
            assert!(jime_session_committed(ptr::null()).is_null());
            assert_eq!(jime_session_preedit_count(ptr::null()), 0);
            assert!(jime_session_preedit_text(ptr::null(), 0).is_null());
            assert!(!jime_session_preedit_highlighted(ptr::null(), 0));
            assert_eq!(jime_session_candidate_count(ptr::null()), 0);
            assert!(jime_session_candidate_surface(ptr::null(), 0).is_null());
            assert!(jime_session_candidate_label(ptr::null(), 0).is_null());
            assert_eq!(jime_session_selected_candidate(ptr::null()), 0);
            jime_session_reset(ptr::null_mut());
            jime_session_free(ptr::null_mut());

            let sess = jime_session_new();
            assert!(!sess.is_null());

            assert!(!jime_session_process_key(sess, 0x20, 0));

            assert!(jime_session_process_key(sess, b't' as u32, 0));
            assert!(jime_session_process_key(sess, b'e' as u32, 0));
            assert_eq!(jime_session_preedit_count(sess), 1);
            let pre_ptr = jime_session_preedit_text(sess, 0);
            assert_eq!(CStr::from_ptr(pre_ptr).to_str().unwrap(), "て");

            assert!(jime_session_process_key(sess, 0x20, 0));
            assert!(jime_session_candidate_count(sess) >= 3);
            assert!(jime_session_preedit_highlighted(sess, 0));
            let cand0 = jime_session_candidate_surface(sess, 0);
            let lbl0 = jime_session_candidate_label(sess, 0);
            assert_eq!(CStr::from_ptr(cand0).to_str().unwrap(), "テ");
            assert_eq!(CStr::from_ptr(lbl0).to_str().unwrap(), "カタカナ");

            assert!(jime_session_select_candidate(sess, 0));
            let comm = jime_session_committed(sess);
            assert!(!comm.is_null());
            assert_eq!(CStr::from_ptr(comm).to_str().unwrap(), "テ");

            jime_session_reset(sess);
            assert_eq!(jime_session_preedit_count(sess), 0);
            jime_session_free(sess);
        }
    }

    #[test]
    fn test_romaji_and_kana_helpers() {
        assert_eq!(romaji_to_hiragana("keshigomu"), "けしごむ");
        assert_eq!(hiragana_to_katakana("けしごむ"), "ケシゴム");
        assert_eq!(katakana_to_hiragana("ケシゴム"), "けしごむ");
        assert_eq!(to_halfwidth_katakana("けしごむ"), "ｹｼｺﾞﾑ");
        assert_eq!(
            to_fullwidth_ascii("Linux 123!"),
            "Ｌｉｎｕｘ\u{3000}１２３！"
        );
        assert_eq!(
            to_halfwidth_ascii("Ｌｉｎｕｘ\u{3000}１２３！"),
            "Linux 123!"
        );
        assert!(is_hiragana_char('あ'));
        assert!(is_katakana_char('ア'));
        assert!(is_single_mora_hiragana("あ"));
        assert!(is_single_mora_hiragana("しゃ"));
        assert!(!is_single_mora_hiragana("あい"));
    }

    #[test]
    fn test_anchor_conversions_stay_right() {
        // eval/anchors.tsv lists conversions that must stay right; `jime train`
        // keeps them right too when it relearns data/learned_costs.tsv.
        let cases = parse_eval_cases(include_str!("../eval/anchors.tsv"));
        assert!(cases.len() > 250);
        let wrong: Vec<String> = run_eval(&cases)
            .results
            .iter()
            .filter(|r| r.distance > 0)
            .map(|r| format!("{}: {} (expected {})", r.input, r.actual, r.expected))
            .collect();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn test_learned_costs_round_trip() {
        use crate::grammar::Pos;
        use crate::learned::{Feature, LearnedCosts};
        let mut learned = LearnedCosts::default();
        learned.add(&Feature::Word("かみ".into(), "紙".into(), Pos::Noun), -20);
        learned.add(&Feature::Pair("".into(), "紙".into()), 7);
        learned.add(
            &Feature::Colloc("髪".into(), "を".into(), "切る".into()),
            -40,
        );
        let again = LearnedCosts::parse(&learned.to_tsv());
        assert_eq!(again.len(), 3);
        assert_eq!(again.word("かみ", "紙", Pos::Noun), -20);
        assert_eq!(again.word("かみ", "紙", Pos::Pronoun), 0);
        assert_eq!(again.pair("", "紙"), 7);
        assert_eq!(
            again.colloc_ids(again.id("髪"), again.id("を"), again.id("切る")),
            -40
        );
        assert_eq!(Pos::from_name("VerbKatei"), Some(Pos::VerbKatei));
        assert_eq!(Pos::from_name("Nope"), None);

        // Every kind survives being written and read back.
        let mut all = LearnedCosts::default();
        let features = [
            Feature::Word("かみ".into(), "紙".into(), Pos::Noun),
            Feature::Pair("紙".into(), "を".into()),
            Feature::Colloc("髪".into(), "を".into(), "切る".into()),
            Feature::PosNext(Pos::Noun, "を".into()),
            Feature::PrevPos("を".into(), Pos::VerbRentai),
            Feature::Band(Pos::Noun, 7),
            Feature::PosPos(Pos::Noun, Pos::ParticleCase),
            Feature::Trigger("髪".into(), "切る".into()),
        ];
        for (i, f) in features.iter().enumerate() {
            all.add(f, -10 - i as i32);
        }
        let again = LearnedCosts::parse(&all.to_tsv());
        assert_eq!(again.len(), features.len());
        for (i, f) in features.iter().enumerate() {
            assert_eq!(again.weight(f), -10 - i as i32, "{:?}", f);
        }
    }

    #[test]
    fn test_learned_corrections_apply_where_path_features_says() {
        // `jime train` credits a path with the corrections `path_features` lists, so
        // the lattice has to charge exactly those: give each correction of a path
        // its own bonus and the path must get cheaper by their sum.
        use crate::grammar::Pos;
        use crate::learned::{path_features, Feature, LearnedCosts};
        use std::collections::HashMap;
        let conv = Converter::isolated();
        let empty = LearnedCosts::default();
        for hira in [
            "きょうはあめがふっているのでかさをもっていきます。",
            "わたしはがっこうでにほんごをべんきょうしました",
            "れいぞうこにぴくるすのはいったびんがある",
            "かれはそのじこでひだりあしをけがした、とききました",
            "あしたのごご３じにえきでまちあわせしよう",
        ] {
            let (base_cost, base) = conv
                .best_paths(hira, None, &empty, None)
                .into_iter()
                .next()
                .expect("a path");
            let text: String = base.iter().map(|t| t.surface.as_str()).collect();
            let mut counts: HashMap<Feature, i32> = HashMap::new();
            for f in path_features(&base) {
                *counts.entry(f).or_default() += 1;
            }
            let mut learned = LearnedCosts::default();
            let mut expected = 0;
            for (i, (f, n)) in counts.iter().enumerate() {
                let bonus = -(1 + (i as i32 % 9));
                learned.add(f, bonus);
                expected += n * bonus;
            }
            let (cost, path) = conv
                .best_paths(hira, None, &learned, Some(&text))
                .into_iter()
                .next()
                .expect("the same path");
            let words = |p: &[crate::rerank::TokenSpan]| -> Vec<(String, Pos)> {
                p.iter().map(|t| (t.surface.clone(), t.pos)).collect()
            };
            assert_eq!(words(&path), words(&base), "{}", hira);
            assert_eq!(cost - base_cost, expected, "{}", hira);
        }
    }

    #[test]
    fn test_long_sentences_accuracy() {
        let summary = run_benchmarks(false);
        assert_eq!(summary.mora_rank1_hits, summary.mora_total);
        assert_eq!(summary.sentence_exact_hits, summary.sentence_total);
    }

    #[test]
    fn test_small_kana_variants_and_oov_fallback() {
        let conv = Converter::new();
        let empty_res = conv.convert_hiragana("", None);
        assert!(empty_res.segments.is_empty());
        assert!(empty_res.sentence_candidates.is_empty());

        for (hira, small_h, small_k) in [
            ("あ", "ぁ", "ァ"),
            ("い", "ぃ", "ィ"),
            ("う", "ぅ", "ゥ"),
            ("え", "ぇ", "ェ"),
            ("お", "ぉ", "ォ"),
            ("つ", "っ", "ッ"),
            ("や", "ゃ", "ャ"),
            ("ゆ", "ゅ", "ュ"),
            ("よ", "ょ", "ョ"),
            ("わ", "ゎ", "ヮ"),
        ] {
            let res = conv.convert_hiragana(hira, None);
            let cands = &res.segments[0].candidates;
            assert!(cands.iter().any(|c| c.surface == small_h));
            assert!(cands.iter().any(|c| c.surface == small_k));
        }

        let oov = conv.convert_hiragana("ぬるぽがっ", Some("nurupogatsu"));
        assert!(!oov.surface().is_empty());
        assert!(!oov.sentence_candidates.is_empty());
    }

    #[test]
    fn test_ffi_modifiers_function_keys_and_number_selection() {
        unsafe {
            let sess = jime_session_new();

            assert!(!jime_session_process_key(sess, b'a' as u32, 1 << 3));
            assert!(!jime_session_process_key(sess, b'a' as u32, 1 << 6));
            assert!(jime_session_process_key(sess, b'1' as u32, 0));
            assert_eq!(
                CStr::from_ptr(jime_session_preedit_text(sess, 0))
                    .to_str()
                    .unwrap(),
                "1"
            );
            assert!(jime_session_process_key(sess, 0xff1b, 0));
            assert_eq!(jime_session_preedit_count(sess), 0);

            assert!(jime_session_process_key(sess, b'k' as u32, 0));
            assert!(jime_session_process_key(sess, b'a' as u32, 0));

            assert!(jime_session_process_key(sess, 0xffc4, 0));
            let pre_f7 = CStr::from_ptr(jime_session_preedit_text(sess, 0))
                .to_str()
                .unwrap();
            assert_eq!(pre_f7, "カ");

            assert!(jime_session_process_key(sess, 0xffc3, 0));
            let pre_f6 = CStr::from_ptr(jime_session_preedit_text(sess, 0))
                .to_str()
                .unwrap();
            assert_eq!(pre_f6, "か");

            assert!(jime_session_process_key(sess, b'k' as u32, 1 << 2));
            let pre_ctrl_k = CStr::from_ptr(jime_session_preedit_text(sess, 0))
                .to_str()
                .unwrap();
            assert_eq!(pre_ctrl_k, "カ");

            assert!(jime_session_process_key(sess, 0x31, 0));
            let comm = CStr::from_ptr(jime_session_committed(sess))
                .to_str()
                .unwrap();
            assert_eq!(comm, "カ");

            assert!(jime_session_process_key(sess, b'n' as u32, 0));
            assert!(jime_session_process_key(sess, b'e' as u32, 0));
            let flushed_ptr = jime_session_flush(sess);
            assert!(!flushed_ptr.is_null());
            let flushed = CStr::from_ptr(flushed_ptr).to_str().unwrap();
            assert_eq!(flushed, "ね");

            jime_session_free(sess);
        }
    }

    #[test]
    fn test_daemon_unix_socket_roundtrip() {
        use crate::daemon::{run_daemon, DaemonResponse};
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        let sock_path =
            std::env::temp_dir().join(format!("jime_daemon_test_{}.sock", std::process::id()));
        let sock_clone = sock_path.clone();

        std::thread::spawn(move || {
            let _ = run_daemon(Some(sock_clone));
        });

        let mut connected = None;
        for _ in 0..30 {
            if let Ok(s) = UnixStream::connect(&sock_path) {
                connected = Some(s);
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        let mut stream = connected.expect("Failed to connect to test daemon socket");
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();

        stream
            .write_all(b"{\"action\":\"convert\",\"input\":\"niwaniwaniwaniwatorigairu\"}\n")
            .unwrap();
        stream.flush().unwrap();

        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let resp: DaemonResponse = serde_json::from_str(&line).unwrap();
        assert!(resp.ok);
        assert_eq!(resp.surface, "庭には二羽鶏がいる");

        stream
            .write_all(b"{\"action\":\"katakana\",\"input\":\"te\"}\n")
            .unwrap();
        stream.flush().unwrap();
        line.clear();
        reader.read_line(&mut line).unwrap();
        let resp_kata: DaemonResponse = serde_json::from_str(&line).unwrap();
        assert!(resp_kata.ok);
        assert_eq!(resp_kata.surface, "テ");
        assert_eq!(resp_kata.half_katakana, "ﾃ");

        let _ = std::fs::remove_file(&sock_path);
    }

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0 >> 33
        }
        fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
            &items[(self.next() as usize) % items.len()]
        }
    }

    #[test]
    fn fuzz_probe_converter_and_session() {
        let iters: usize = std::env::var("JIME_FUZZ_ITERS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(300);
        let mut rng = Lcg(0x5eed);
        let alphabet: Vec<char> = "aiueokstnhmyrwgzdbpfjvlxcqAKZ-,.[]/'?!0123456789 "
            .chars()
            .collect();
        let kana: Vec<char> = "あいうえおかきくけこんっゃゅょぁーアイウヴ漢字。、"
            .chars()
            .collect();
        let conv = Converter::new();
        let mut failures = Vec::new();
        for _ in 0..iters {
            let len = 1 + (rng.next() % 40) as usize;
            let romaji: String = (0..len).map(|_| *rng.pick(&alphabet)).collect();
            let res = conv.convert_romaji(&romaji);
            let joined: String = res.segments.iter().map(|s| s.reading.as_str()).collect();
            if !res.segments.is_empty() && joined != res.normalized_reading {
                failures.push(format!(
                    "reading lost: {:?} -> segs {:?} vs {:?}",
                    romaji, joined, res.normalized_reading
                ));
            }
            let kana_in: String = (0..len.min(20)).map(|_| *rng.pick(&kana)).collect();
            let res2 = conv.convert_hiragana(&kana_in, None);
            let joined2: String = res2.segments.iter().map(|s| s.reading.as_str()).collect();
            if joined2 != res2.normalized_reading {
                failures.push(format!(
                    "kana reading lost: {:?} -> {:?} vs {:?}",
                    kana_in, joined2, res2.normalized_reading
                ));
            }
        }
        let cmds = [
            KeyCommand::Space,
            KeyCommand::ShiftSpace,
            KeyCommand::Tab,
            KeyCommand::ShiftTab,
            KeyCommand::Enter,
            KeyCommand::Backspace,
            KeyCommand::Escape,
            KeyCommand::Left,
            KeyCommand::Right,
            KeyCommand::ShiftLeft,
            KeyCommand::ShiftRight,
            KeyCommand::Up,
            KeyCommand::Down,
            KeyCommand::PageUp,
            KeyCommand::PageDown,
            KeyCommand::F6,
            KeyCommand::F7,
            KeyCommand::F8,
            KeyCommand::F9,
            KeyCommand::F10,
            KeyCommand::CtrlJ,
            KeyCommand::CtrlK,
            KeyCommand::CtrlL,
            KeyCommand::SelectCandidate(0),
            KeyCommand::SelectCandidate(3),
            KeyCommand::SelectCandidate(40),
        ];
        for _ in 0..iters {
            let mut sess = InputSession::new();
            for _ in 0..60 {
                let cmd = if rng.next().is_multiple_of(3) {
                    *rng.pick(&cmds)
                } else {
                    KeyCommand::Char(*rng.pick(&alphabet))
                };
                let r = sess.handle_key(cmd);
                if !r.candidates.is_empty() && r.selected_candidate >= r.candidates.len() {
                    failures.push(format!(
                        "selected {} >= {} after {:?}",
                        r.selected_candidate,
                        r.candidates.len(),
                        cmd
                    ));
                }
                if r.state == SessionState::Converting
                    && r.preedit.iter().filter(|p| p.highlighted).count() != 1
                {
                    failures.push(format!(
                        "converting without exactly one active segment after {:?}: {:?}",
                        cmd, r.preedit
                    ));
                }
                if let Some(c) = &r.committed {
                    if c.is_empty() {
                        failures.push(format!("empty commit after {:?}", cmd));
                    }
                }
            }
        }
        failures.sort();
        failures.dedup();
        assert!(
            failures.is_empty(),
            "{} failures, first: {:#?}",
            failures.len(),
            &failures[..failures.len().min(15)]
        );
    }

    #[test]
    fn test_daemon_refuses_to_replace_regular_file() {
        use crate::daemon::run_daemon;

        let path =
            std::env::temp_dir().join(format!("jime_daemon_file_{}.txt", std::process::id()));
        std::fs::write(&path, "keep me").unwrap();
        let err = run_daemon(Some(path.clone())).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "keep me");
        let _ = std::fs::remove_file(&path);
    }
}
