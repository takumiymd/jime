use jime::benchmark::run_benchmarks;
use jime::converter::Converter;
use jime::daemon::{default_socket_path, run_daemon, DaemonResponse, DaemonSegment};
use jime::history::UserHistory;
use jime::kana::{hiragana_to_katakana, katakana_to_hiragana, to_halfwidth_katakana};
use jime::romaji::romaji_to_hiragana;
use jime::session::{InputSession, KeyCommand};
use std::env;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process::Command;

fn main() {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        print_usage();
        return;
    }

    match args[0].as_str() {
        "convert" | "c" => cmd_convert(&args[1..]),
        "katakana" | "k" => cmd_katakana(&args[1..]),
        "hiragana" | "h" => cmd_hiragana(&args[1..]),
        "benchmark" | "bench" => {
            run_benchmarks(true);
        }
        "repl" => cmd_repl(),
        "dict" => cmd_dict(&args[1..]),
        "daemon" => {
            let sock = args.get(1).map(PathBuf::from);
            if let Err(e) = run_daemon(sock) {
                eprintln!("daemon error: {}", e);
                std::process::exit(1);
            }
        }
        "doctor" => cmd_doctor(),
        "help" | "--help" | "-h" => print_usage(),
        "version" | "--version" | "-V" => {
            println!("jime {}", env!("CARGO_PKG_VERSION"));
        }
        _ => {
            cmd_convert(&args);
        }
    }
}

fn print_usage() {
    println!("jime {}", env!("CARGO_PKG_VERSION"));
    println!("JIME: Contextual Japanese Input Method Engine and kana-kanji converter for Linux\n");
    println!("USAGE:");
    println!("  jime convert [--json] <romaji-or-kana>   Convert input to Japanese");
    println!("  jime katakana [--half] <input>           Convert input to identical Katakana");
    println!("  jime hiragana <input>                    Convert input to Hiragana");
    println!("  jime repl                                Interactive conversion shell");
    println!("  jime benchmark                           Run accuracy and latency benchmark suite");
    println!("  jime dict list                           List custom user dictionary words");
    println!("  jime dict add <reading> <surface> [pos]  Add word to custom dictionary");
    println!("  jime dict remove <reading> <surface>     Remove word from custom dictionary");
    println!("  jime daemon [socket]                     Start UNIX socket conversion daemon");
    println!("  jime doctor                              Diagnose Linux / Wayland / Fcitx5 setup");
}

fn cmd_convert(args: &[String]) {
    let mut json_mode = false;
    let mut parts = Vec::new();
    for a in args {
        if a == "--json" || a == "-j" {
            json_mode = true;
        } else {
            parts.push(a.as_str());
        }
    }
    let input = parts.join("");
    if input.is_empty() {
        print_usage();
        return;
    }

    let converter = Converter::new();
    let is_ascii = input.is_ascii();
    let res = if is_ascii {
        converter.convert_romaji(&input)
    } else {
        let hira = katakana_to_hiragana(&input);
        converter.convert_hiragana(&hira, None)
    };

    if json_mode {
        let resp = DaemonResponse {
            ok: true,
            surface: res.surface(),
            reading: res.normalized_reading.clone(),
            katakana: hiragana_to_katakana(&res.normalized_reading),
            half_katakana: to_halfwidth_katakana(&res.normalized_reading),
            segments: res
                .segments
                .iter()
                .map(|s| DaemonSegment {
                    reading: s.reading.clone(),
                    surface: s.current_surface().to_string(),
                    candidates: s.candidates.iter().map(|c| c.surface.clone()).collect(),
                })
                .collect(),
            sentence_candidates: res.sentence_candidates.clone(),
        };
        if let Ok(js) = serde_json::to_string_pretty(&resp) {
            println!("{}", js);
        }
        return;
    }

    println!("{}", res.surface());
    println!("  reading   : {}", res.normalized_reading);
    println!(
        "  katakana  : {}",
        hiragana_to_katakana(&res.normalized_reading)
    );
    let seg_strs: Vec<String> = res
        .segments
        .iter()
        .map(|s| format!("{}[{}]", s.current_surface(), s.reading))
        .collect();
    println!("  segments  : {}", seg_strs.join(" | "));
    if res.segments.len() == 1 {
        let top: Vec<&str> = res.segments[0]
            .candidates
            .iter()
            .take(8)
            .map(|c| c.surface.as_str())
            .collect();
        println!("  candidates: {}", top.join("  "));
    } else if !res.sentence_candidates.is_empty() {
        let top: Vec<&str> = res
            .sentence_candidates
            .iter()
            .take(5)
            .map(|s| s.as_str())
            .collect();
        println!("  n-best    : {}", top.join(" / "));
    }
}

fn cmd_katakana(args: &[String]) {
    let mut half = false;
    let mut parts = Vec::new();
    for a in args {
        if a == "--half" || a == "-h" {
            half = true;
        } else {
            parts.push(a.as_str());
        }
    }
    let input = parts.join("");
    let hira = if input.is_ascii() {
        romaji_to_hiragana(&input)
    } else {
        katakana_to_hiragana(&input)
    };
    if half {
        println!("{}", to_halfwidth_katakana(&hira));
    } else {
        println!("{}", hiragana_to_katakana(&hira));
    }
}

fn cmd_hiragana(args: &[String]) {
    let input = args.join("");
    let hira = if input.is_ascii() {
        romaji_to_hiragana(&input)
    } else {
        katakana_to_hiragana(&input)
    };
    println!("{}", hira);
}

fn cmd_dict(args: &[String]) {
    let mut hist = UserHistory::load();
    match args.first().map(|s| s.as_str()).unwrap_or("list") {
        "list" => {
            if hist.custom_words.is_empty() {
                println!("No custom words registered.");
                return;
            }
            for w in &hist.custom_words {
                println!("{:<16} -> {:<16} ({})", w.reading, w.surface, w.pos);
            }
        }
        "add" => {
            if args.len() < 3 {
                eprintln!("Usage: jime dict add <reading> <surface> [pos]");
                return;
            }
            let reading = if args[1].is_ascii() {
                romaji_to_hiragana(&args[1])
            } else {
                katakana_to_hiragana(&args[1])
            };
            let surface = &args[2];
            let pos = args.get(3).map(|s| s.as_str()).unwrap_or("noun");
            hist.add_custom_word(&reading, surface, pos);
            println!("Added: {} -> {} ({})", reading, surface, pos);
        }
        "remove" | "rm" => {
            if args.len() < 3 {
                eprintln!("Usage: jime dict remove <reading> <surface>");
                return;
            }
            let reading = if args[1].is_ascii() {
                romaji_to_hiragana(&args[1])
            } else {
                katakana_to_hiragana(&args[1])
            };
            if hist.remove_custom_word(&reading, &args[2]) {
                println!("Removed: {} -> {}", reading, args[2]);
            } else {
                println!("Entry not found.");
            }
        }
        _ => print_usage(),
    }
}

fn cmd_repl() {
    println!("JIME Interactive Shell");
    println!("Commands: :k <text> (Katakana), :h <text> (Hiragana), :q (Quit)");
    println!("Or type any romaji/hiragana line to inspect conversion and candidates.\n");

    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut session = InputSession::new();

    loop {
        print!("jime> ");
        let _ = stdout.flush();
        let mut line = String::new();
        if stdin.lock().read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == ":q" || trimmed == "quit" || trimmed == "exit" {
            break;
        }
        if let Some(rest) = trimmed.strip_prefix(":k ") {
            cmd_katakana(&[rest.to_string()]);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix(":h ") {
            cmd_hiragana(&[rest.to_string()]);
            continue;
        }

        session.reset();
        for ch in trimmed.chars() {
            session.handle_key(KeyCommand::Char(ch));
        }
        let resp = session.handle_key(KeyCommand::Space);
        let full: String = resp.preedit.iter().map(|p| p.text.as_str()).collect();
        println!("  Result    : {}", full);
        let segs: Vec<String> = resp
            .preedit
            .iter()
            .map(|p| {
                if p.highlighted {
                    format!("[{}]", p.text)
                } else {
                    p.text.clone()
                }
            })
            .collect();
        println!("  Segments  : {}", segs.join(" "));
        let cands: Vec<String> = resp
            .candidates
            .iter()
            .take(8)
            .enumerate()
            .map(|(i, c)| format!("{}:{}({})", i + 1, c.surface, c.label))
            .collect();
        println!("  Candidates: {}\n", cands.join("  "));
    }
}

fn cmd_doctor() {
    println!("JIME Environment Diagnostics");
    println!("----------------------------");
    let wayland = env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "unset".to_string());
    let qt_im = env::var("QT_IM_MODULE").unwrap_or_else(|_| "unset".to_string());
    let gtk_im = env::var("GTK_IM_MODULE")
        .unwrap_or_else(|_| "unset (native Wayland text-input-v3)".to_string());
    let xmod = env::var("XMODIFIERS").unwrap_or_else(|_| "unset".to_string());

    println!("WAYLAND_DISPLAY : {}", wayland);
    println!("QT_IM_MODULE    : {}", qt_im);
    println!("GTK_IM_MODULE   : {}", gtk_im);
    println!("XMODIFIERS      : {}", xmod);
    println!("Daemon Socket   : {}", default_socket_path().display());

    let fcitx_running = Command::new("pgrep")
        .arg("-x")
        .arg("fcitx5")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    println!(
        "Fcitx5 Process  : {}",
        if fcitx_running {
            "running"
        } else {
            "not running"
        }
    );

    let addon_sys = PathBuf::from("/usr/lib/fcitx5/libfcitx5_jime.so").exists();
    let addon_local = dirs::data_local_dir()
        .map(|d| d.join("fcitx5/addon/jime.conf").exists())
        .unwrap_or(false);
    println!(
        "Fcitx5 Addon    : {}",
        if addon_sys {
            "installed (/usr/lib/fcitx5/libfcitx5_jime.so)"
        } else if addon_local {
            "installed (user ~/.local/share/fcitx5)"
        } else {
            "not installed yet (run ./install.sh)"
        }
    );
}
