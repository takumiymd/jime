use jime::benchmark::{parse_eval_cases, run_benchmarks, run_eval};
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
        "eval" => cmd_eval(&args[1..]),
        "explain" => cmd_explain(&args[1..]),
        "train" => cmd_train(&args[1..]),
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
        "model" => cmd_model(),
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
    println!("  jime eval [--failures|--tsv] <file>...   Score conversion against reading/expected pairs");
    println!(
        "  jime explain [--target <text>] <input>   Show how the best sentence paths were scored"
    );
    println!(
        "  jime train <train.tsv> [--dev <dev.tsv>] Learn data/learned_costs.tsv from examples"
    );
    println!("  jime dict list                          List custom user dictionary words");
    println!("  jime dict add <reading> <surface> [pos]  Add word to custom dictionary");
    println!("  jime dict remove <reading> <surface>     Remove word from custom dictionary");
    println!("  jime dict lookup <reading>               Show the built-in words for a reading");
    println!("  jime daemon [socket]                     Start UNIX socket conversion daemon");
    println!("  jime doctor                              Diagnose Linux / Wayland / Fcitx5 setup");
    println!("  jime model < lines.tsv                   Run kanaformer alone on context<TAB>kana[<TAB>text]...");
}

/// Kanaformer by itself, for checking it against the Python model: each line of stdin is
/// `context<TAB>kana<TAB>text...`; prints the model's own text, then each text's surprise
/// in nats.
fn cmd_model() {
    let Some(model) = jime::kanaformer::Kanaformer::global() else {
        eprintln!("no kanaformer model: set JIME_KANAFORMER or install jime/kanaformer.bin");
        std::process::exit(1);
    };
    let stdout = io::stdout();
    let mut out = stdout.lock();
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let mut fields = line.split('\t');
        let context = fields.next().unwrap_or("").replace("\\n", "\n");
        let kana = fields.next().unwrap_or("");
        let texts: Vec<&str> = fields.collect();
        let Some(reading) = model.read(&context, kana) else {
            let _ = writeln!(out);
            continue;
        };
        let mut row = vec![model.convert(&reading)];
        row.extend(
            model
                .surprise(&reading, &texts)
                .iter()
                .map(|s| format!("{s:.4}")),
        );
        let _ = writeln!(out, "{}", row.join("\t"));
    }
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

fn cmd_eval(args: &[String]) {
    let mut show_failures = false;
    let mut tsv = false;
    let mut diagnose = false;
    let mut nbest = false;
    let mut files = Vec::new();
    for a in args {
        match a.as_str() {
            "--failures" | "-f" => show_failures = true,
            "--tsv" => tsv = true,
            "--diagnose" => diagnose = true,
            "--nbest" => nbest = true,
            _ => files.push(a.as_str()),
        }
    }
    if files.is_empty() {
        eprintln!("Usage: jime eval [--failures | --tsv | --diagnose | --nbest] <file.tsv>...");
        eprintln!("Each line: <kana or romaji><TAB><expected text>[<TAB><text before it>];");
        eprintln!("\\n in the text before it is a new line, and # starts a comment.");
        eprintln!("--tsv prints input, expected and actual for every case (summary on stderr).");
        eprintln!("--diagnose sorts each miss: the words can't spell it, the search dropped it,");
        eprintln!("or it scored below the output (with the cost gap).");
        eprintln!("--nbest prints input, expected and the five best sentences as cost:sentence,");
        eprintln!("as the lattice ranks them, before Kanaformer reads them.");
        std::process::exit(2);
    }
    for path in files {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("{}: {}", path, e);
                std::process::exit(1);
            }
        };
        let cases = parse_eval_cases(&text);
        if nbest {
            for line in jime::benchmark::nbest(&cases, jime::rerank::EXTERNAL_SCORER_TOP_N) {
                println!("{}", line);
            }
            continue;
        }
        let summary = run_eval(&cases);
        if diagnose {
            let misses = jime::benchmark::diagnose(&summary.results);
            let mut counts = [0usize; 3];
            for (i, miss, margin) in &misses {
                let r = &summary.results[*i];
                counts[*miss as usize] += 1;
                println!(
                    "{:?}\t{}\t{}\t{}\t{}",
                    miss, margin, r.input, r.expected, r.actual
                );
            }
            eprintln!(
                "{}: {} wrong: {} unreachable, {} search misses, {} scored below the output",
                path,
                misses.len(),
                counts[0],
                counts[1],
                counts[2]
            );
            continue;
        }
        if tsv {
            for r in &summary.results {
                println!("{}\t{}\t{}", r.input, r.expected, r.actual);
            }
        } else if show_failures {
            for r in summary.results.iter().filter(|r| r.distance > 0) {
                println!("- {}", r.input);
                println!("  expected: {}", r.expected);
                println!("  actual  : {}", r.actual);
            }
        }
        let line = format!(
            "{}: {}/{} exact ({:.1}%), char accuracy {:.2}%, avg {} us",
            path,
            summary.exact,
            summary.results.len(),
            summary.sentence_accuracy() * 100.0,
            summary.char_accuracy() * 100.0,
            summary.total_us / (summary.results.len() as u128).max(1)
        );
        if tsv {
            eprintln!("{}", line);
        } else {
            println!("{}", line);
        }
    }
}

fn cmd_train(args: &[String]) {
    let usage = "Usage: jime train <train.tsv> [--dev <dev.tsv>] [--anchors <anchors.tsv>] \
                 [--anchor-weight N] [--epochs N] [--margin N] [--step N] [--min N] \
                 [--max N] [--support N] [--kinds wpcqbkh] [--seed N] [--out <file>] \
                 [--list-unreachable <file>]";
    let mut opts = jime::train::TrainOptions::default();
    let (mut train_path, mut dev_path, mut out) =
        (None, None, "data/learned_costs.tsv".to_string());
    let mut anchors_path = None;
    let mut unreachable_path = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--dev" => dev_path = it.next().cloned(),
            "--out" => out = it.next().cloned().unwrap_or(out),
            "--epochs" => {
                opts.epochs = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(opts.epochs)
            }
            "--max" => {
                opts.max_abs = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(opts.max_abs)
            }
            "--min" => {
                opts.min_abs = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(opts.min_abs)
            }
            "--support" => {
                opts.min_support = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(opts.min_support)
            }
            "--kinds" => opts.kinds = it.next().cloned().unwrap_or(opts.kinds),
            "--margin" => {
                opts.margin = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(opts.margin)
            }
            "--step" => opts.step = it.next().and_then(|v| v.parse().ok()).unwrap_or(opts.step),
            "--anchors" => anchors_path = it.next().cloned(),
            "--seed" => opts.seed = it.next().and_then(|v| v.parse().ok()).unwrap_or(opts.seed),
            "--list-unreachable" => unreachable_path = it.next().cloned(),
            "--anchor-weight" => {
                opts.anchor_weight = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(opts.anchor_weight)
            }
            _ if train_path.is_none() => train_path = Some(a.clone()),
            _ => {
                eprintln!("{}", usage);
                std::process::exit(2);
            }
        }
    }
    let Some(train_path) = train_path else {
        eprintln!("{}", usage);
        eprintln!("Each line: <kana><TAB><expected text>. Learns from the hand-written costs");
        eprintln!("alone, ignoring the corrections already shipped, and writes new ones.");
        std::process::exit(2);
    };
    // Before anything loads the lexicon, so the old corrections stay out of it.
    jime::learned::disable_builtin();
    let read = |p: &str| match std::fs::read_to_string(p) {
        Ok(t) => parse_eval_cases(&t),
        Err(e) => {
            eprintln!("{}: {}", p, e);
            std::process::exit(1);
        }
    };
    let train = read(&train_path);
    let dev = dev_path.as_deref().map(read).unwrap_or_default();
    let anchors = anchors_path.as_deref().map(read).unwrap_or_default();
    if let Some(path) = unreachable_path {
        // Third column: the text with ｜ where JIME's words stop being able to spell it.
        let conv = Converter::isolated();
        let lines: String = jime::train::unreachable(&train, opts.threads)
            .iter()
            .map(|c| {
                let hira = if c.input.is_ascii() {
                    romaji_to_hiragana(&c.input)
                } else {
                    katakana_to_hiragana(&c.input)
                };
                let at = conv.reachable_prefix(&hira, &c.expected);
                format!(
                    "{}\t{}\t{}｜{}\n",
                    c.input,
                    c.expected,
                    &c.expected[..at],
                    &c.expected[at..]
                )
            })
            .collect();
        if let Err(e) = std::fs::write(&path, lines) {
            eprintln!("{}: {}", path, e);
            std::process::exit(1);
        }
        eprintln!("wrote the examples JIME can't spell to {}", path);
        return;
    }
    eprintln!(
        "training on {} sentences and {} anchors, {} for scoring",
        train.len(),
        anchors.len(),
        dev.len()
    );
    let learned = jime::train::train(&train, &anchors, &dev, &opts, |m| eprintln!("{}", m));
    let header = "# Cost corrections learned by `jime train` (see src/learned.rs and eval/README.md).\n\
                  # w reading surface pos delta | p previous next delta | c noun particle lemma delta\n\
                  # q pos next delta | r previous pos delta | b pos band delta | k pos pos delta\n\
                  # h earlier later delta\n";
    if let Err(e) = std::fs::write(&out, format!("{}{}", header, learned.to_tsv())) {
        eprintln!("{}: {}", out, e);
        std::process::exit(1);
    }
    eprintln!("wrote {} corrections to {}", learned.len(), out);
}

fn cmd_explain(args: &[String]) {
    let mut target = None;
    let mut parts = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--target" {
            target = it.next().cloned();
        } else {
            parts.push(a.as_str());
        }
    }
    let input = parts.join("");
    if input.is_empty() {
        eprintln!("Usage: jime explain [--target <text>] <romaji-or-kana>");
        eprintln!("--target also shows the cheapest way to spell <text>, to compare.");
        std::process::exit(2);
    }
    let converter = Converter::isolated();
    let (hira, raw) = if input.is_ascii() {
        (romaji_to_hiragana(&input), Some(input.as_str()))
    } else {
        (katakana_to_hiragana(&input), None)
    };
    if let Some(target) = &target {
        match converter.explain_target(&hira, raw, target) {
            Some((cost, tokens)) => {
                println!("target:");
                print_explained_path(cost, &tokens);
            }
            None => println!("target: JIME's words can't spell {}", target),
        }
    }
    let mut seen = std::collections::HashSet::new();
    for (cost, tokens) in converter.explain(&hira, raw) {
        let sentence: String = tokens.iter().map(|t| t.surface.as_str()).collect();
        if !seen.insert(sentence) {
            continue;
        }
        print_explained_path(cost, &tokens);
        if seen.len() >= 5 {
            break;
        }
    }
}

/// One path of `jime explain`: its total, then each word with what it added and the
/// learned corrections that applied, marked with their letters from `src/learned.rs`.
fn print_explained_path(cost: i32, tokens: &[jime::rerank::TokenSpan]) {
    use jime::learned::{path_features_by_word, Feature, LearnedCosts};
    let sentence: String = tokens.iter().map(|t| t.surface.as_str()).collect();
    let steps: i32 = tokens.iter().map(|t| t.step_cost).sum();
    println!(
        "{:>6}  {}  (sentence rules {:+})",
        cost,
        sentence,
        cost - steps
    );
    let learned = LearnedCosts::global();
    let by_token: Vec<Vec<String>> = path_features_by_word(tokens)
        .iter()
        .map(|features| {
            features
                .iter()
                .map(|f| {
                    let tag = match f {
                        Feature::Word(..) => "w",
                        Feature::Pair(..) => "p",
                        Feature::Colloc(..) => "c",
                        Feature::PosNext(..) => "q",
                        Feature::PrevPos(..) => "r",
                        Feature::Band(..) => "b",
                        Feature::PosPos(..) => "k",
                        Feature::Trigger(..) => "h",
                    };
                    format!("{}{:+}", tag, learned.weight(f))
                })
                .collect()
        })
        .collect();
    for (t, feats) in tokens.iter().zip(&by_token) {
        println!(
            "        {:>5}  {}[{}] {}  ({})",
            t.step_cost,
            t.surface,
            t.reading,
            t.pos.label(),
            feats.join(" ")
        );
    }
    println!("               end ({})", by_token[tokens.len()].join(" "));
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
        "lookup" => {
            let Some(reading) = args.get(1) else {
                eprintln!("Usage: jime dict lookup <reading>");
                return;
            };
            let reading = if reading.is_ascii() {
                romaji_to_hiragana(reading)
            } else {
                katakana_to_hiragana(reading)
            };
            for e in jime::lexicon::Lexicon::global().lookup(&reading) {
                println!(
                    "{:>5}  {}  {} ({})",
                    e.cost,
                    e.surface,
                    e.pos.label(),
                    e.lemma
                );
            }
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

    let off = env::var_os("JIME_KANAFORMER").is_some_and(|v| v.is_empty());
    let model = match jime::kanaformer::Kanaformer::path() {
        None if off => "off ($JIME_KANAFORMER is empty)".to_string(),
        None => "not installed: converting with the dictionary alone (make model, then install)"
            .to_string(),
        Some(p) => match jime::kanaformer::Kanaformer::load(&p) {
            Ok(m) => {
                let about: serde_json::Value = serde_json::from_str(m.about()).unwrap_or_default();
                let name = about["name"].as_str().unwrap_or("unnamed");
                let size = about["parameters"]
                    .as_f64()
                    .map(|n| format!(", {:.1}M parameters", n / 1e6))
                    .unwrap_or_default();
                format!("{} ({}{})", p.display(), name, size)
            }
            Err(e) => format!("unusable, {}", e),
        },
    };
    println!("Kanaformer      : {}", model);
}
