#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoraCandidate {
    pub surface: String,
    pub reading: String,
    pub label: &'static str,
    pub cost: i32,
}

pub fn hiragana_to_katakana(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let code = ch as u32;
        if (0x3041..=0x3096).contains(&code) || (0x309D..=0x309E).contains(&code) {
            if let Some(mapped) = char::from_u32(code + 0x60) {
                out.push(mapped);
                continue;
            }
        }
        out.push(ch);
    }
    out
}

pub fn katakana_to_hiragana(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let code = ch as u32;
        if (0x30A1..=0x30F6).contains(&code) || (0x30FD..=0x30FE).contains(&code) {
            if let Some(mapped) = char::from_u32(code - 0x60) {
                out.push(mapped);
                continue;
            }
        }
        out.push(ch);
    }
    out
}

pub fn to_fullwidth_ascii(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 3);
    for ch in input.chars() {
        let code = ch as u32;
        if ch == ' ' {
            out.push('\u{3000}');
        } else if (0x21..=0x7E).contains(&code) {
            if let Some(mapped) = char::from_u32(code + 0xFEE0) {
                out.push(mapped);
                continue;
            }
            out.push(ch);
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn to_halfwidth_ascii(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let code = ch as u32;
        if ch == '\u{3000}' {
            out.push(' ');
        } else if (0xFF01..=0xFF5E).contains(&code) {
            if let Some(mapped) = char::from_u32(code - 0xFEE0) {
                out.push(mapped);
                continue;
            }
            out.push(ch);
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn to_halfwidth_katakana(input: &str) -> String {
    let kata = hiragana_to_katakana(input);
    let mut out = String::with_capacity(kata.len());
    for ch in kata.chars() {
        let mapped = match ch {
            '。' => "｡",
            '「' => "｢",
            '」' => "｣",
            '、' => "､",
            '・' => "･",
            'ヲ' => "ｦ",
            'ァ' => "ｧ",
            'ィ' => "ｨ",
            'ゥ' => "ｩ",
            'ェ' => "ｪ",
            'ォ' => "ｫ",
            'ャ' => "ｬ",
            'ュ' => "ｭ",
            'ョ' => "ｮ",
            'ッ' => "ｯ",
            'ー' => "ｰ",
            'ア' => "ｱ",
            'イ' => "ｲ",
            'ウ' => "ｳ",
            'エ' => "ｴ",
            'オ' => "ｵ",
            'カ' => "ｶ",
            'キ' => "ｷ",
            'ク' => "ｸ",
            'ケ' => "ｹ",
            'コ' => "ｺ",
            'サ' => "ｻ",
            'シ' => "ｼ",
            'ス' => "ｽ",
            'セ' => "ｾ",
            'ソ' => "ｿ",
            'タ' => "ﾀ",
            'チ' => "ﾁ",
            'ツ' => "ﾂ",
            'テ' => "ﾃ",
            'ト' => "ﾄ",
            'ナ' => "ﾅ",
            'ニ' => "ﾆ",
            'ヌ' => "ﾇ",
            'ネ' => "ﾈ",
            'ノ' => "ﾉ",
            'ハ' => "ﾊ",
            'ヒ' => "ﾋ",
            'フ' => "ﾌ",
            'ヘ' => "ﾍ",
            'ホ' => "ﾎ",
            'マ' => "ﾏ",
            'ミ' => "ﾐ",
            'ム' => "ﾑ",
            'メ' => "ﾒ",
            'モ' => "ﾓ",
            'ヤ' => "ﾔ",
            'ユ' => "ﾕ",
            'ヨ' => "ﾖ",
            'ラ' => "ﾗ",
            'リ' => "ﾘ",
            'ル' => "ﾙ",
            'レ' => "ﾚ",
            'ロ' => "ﾛ",
            'ワ' => "ﾜ",
            'ン' => "ﾝ",
            'ガ' => "ｶﾞ",
            'ギ' => "ｷﾞ",
            'グ' => "ｸﾞ",
            'ゲ' => "ｹﾞ",
            'ゴ' => "ｺﾞ",
            'ザ' => "ｻﾞ",
            'ジ' => "ｼﾞ",
            'ズ' => "ｽﾞ",
            'ゼ' => "ｾﾞ",
            'ゾ' => "ｿﾞ",
            'ダ' => "ﾀﾞ",
            'ヂ' => "ﾁﾞ",
            'ヅ' => "ﾂﾞ",
            'デ' => "ﾃﾞ",
            'ド' => "ﾄﾞ",
            'バ' => "ﾊﾞ",
            'ビ' => "ﾋﾞ",
            'ブ' => "ﾌﾞ",
            'ベ' => "ﾍﾞ",
            'ボ' => "ﾎﾞ",
            'パ' => "ﾊﾟ",
            'ピ' => "ﾋﾟ",
            'プ' => "ﾌﾟ",
            'ペ' => "ﾍﾟ",
            'ポ' => "ﾎﾟ",
            'ヴ' => "ｳﾞ",
            _ => {
                out.push(ch);
                continue;
            }
        };
        out.push_str(mapped);
    }
    out
}

pub fn is_hiragana_char(ch: char) -> bool {
    let code = ch as u32;
    (0x3041..=0x3096).contains(&code) || ch == 'ー'
}

pub fn is_katakana_char(ch: char) -> bool {
    let code = ch as u32;
    (0x30A1..=0x30FA).contains(&code) || ch == 'ー'
}

pub fn is_single_mora_hiragana(input: &str) -> bool {
    let chars: Vec<char> = input.chars().collect();
    match chars.as_slice() {
        [c] => {
            let code = *c as u32;
            (0x3041..=0x3096).contains(&code)
        }
        [c1, c2] => {
            let code1 = *c1 as u32;
            let is_base = (0x3041..=0x3096).contains(&code1)
                && !matches!(
                    *c1,
                    'ゃ' | 'ゅ' | 'ょ' | 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'ゎ' | 'っ' | 'ん'
                );
            let is_small = matches!(
                *c2,
                'ゃ' | 'ゅ' | 'ょ' | 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'ゎ'
            );
            is_base && is_small
        }
        _ => false,
    }
}

pub fn small_kana_variant(hira: &str) -> Option<(&'static str, &'static str)> {
    match hira {
        "あ" => Some(("ぁ", "ァ")),
        "い" => Some(("ぃ", "ィ")),
        "う" => Some(("ぅ", "ゥ")),
        "え" => Some(("ぇ", "ェ")),
        "お" => Some(("ぉ", "ォ")),
        "つ" => Some(("っ", "ッ")),
        "や" => Some(("ゃ", "ャ")),
        "ゆ" => Some(("ゅ", "ュ")),
        "よ" => Some(("ょ", "ョ")),
        "わ" => Some(("ゎ", "ヮ")),
        "か" => Some(("ヵ", "ヶ")),
        "け" => Some(("ヶ", "ヵ")),
        _ => None,
    }
}

pub fn common_single_mora_kanji(hira: &str) -> &'static [&'static str] {
    match hira {
        "あ" => &["亜", "有", "在", "吾", "阿"],
        "い" => &["胃", "意", "位", "医", "衣", "井", "異"],
        "う" => &["宇", "羽", "卯", "鵜", "兎"],
        "え" => &["絵", "画", "得", "柄", "枝", "江", "恵"],
        "お" => &["尾", "御", "雄", "緒", "小"],
        "か" => &["課", "化", "科", "可", "火", "家", "蚊", "香", "佳"],
        "き" => &["気", "木", "来", "期", "機", "記", "器", "基", "黄", "生"],
        "く" => &["区", "句", "苦", "九", "来", "工", "久"],
        "け" => &["毛", "家", "気", "計", "係"],
        "こ" => &["子", "個", "小", "湖", "粉", "弧", "故", "古"],
        "さ" => &["差", "左", "佐", "査", "砂"],
        "し" => &[
            "市", "氏", "詩", "師", "紙", "史", "四", "詞", "死", "歯", "誌", "資", "志",
        ],
        "す" => &["素", "巣", "酢", "州", "数", "主"],
        "せ" => &["背", "瀬", "世", "畝"],
        "そ" => &["祖", "素", "組", "疎", "礎"],
        "た" => &["他", "田", "多", "太", "足"],
        "ち" => &["地", "知", "血", "値", "智", "千", "治"],
        "つ" => &["津", "都", "対", "通"],
        "て" => &["手", "点", "天"],
        "と" => &["戸", "都", "度", "途", "徒", "十", "斗"],
        "な" => &["名", "菜", "無", "奈", "那", "成"],
        "に" => &["二", "荷", "似", "煮", "仁"],
        "ぬ" => &["塗", "奴"],
        "ね" => &["根", "値", "音", "寝", "子"],
        "の" => &["野", "之", "能"],
        "は" => &["葉", "歯", "派", "波", "羽", "刃", "端", "破"],
        "ひ" => &["日", "火", "比", "費", "非", "碑", "灯", "陽", "妃"],
        "ふ" => &["府", "負", "符", "譜", "歩", "富", "婦", "部"],
        "へ" => &["経", "減", "辺", "部"],
        "ほ" => &["歩", "保", "穂", "補", "帆", "火"],
        "ま" => &["間", "真", "魔", "麻", "目"],
        "み" => &["実", "身", "見", "味", "美", "未", "三", "巳"],
        "む" => &["無", "夢", "務", "六", "武"],
        "め" => &["目", "芽", "眼", "女", "面"],
        "も" => &["藻", "喪", "模", "面", "茂"],
        "や" => &["屋", "矢", "夜", "野", "八", "家"],
        "ゆ" => &["湯", "油", "由", "柚", "癒"],
        "よ" => &["世", "夜", "余", "四", "予", "代", "良"],
        "ら" => &["等", "良", "羅", "裸"],
        "り" => &["理", "利", "里", "離", "梨", "吏"],
        "る" => &["留", "流", "類", "瑠"],
        "れ" => &["例", "礼", "麗", "令"],
        "ろ" => &["路", "炉", "露", "呂", "櫓"],
        "わ" => &["和", "輪", "話", "環", "我"],
        "を" => &["尾", "緒", "小"],
        "ん" => &[],
        "が" => &["画", "我", "芽", "雅", "蛾", "賀"],
        "ぎ" => &["義", "議", "技", "疑", "儀", "戯", "擬"],
        "ぐ" => &["具", "愚", "群"],
        "げ" => &["下", "外", "解", "夏"],
        "ご" => &["語", "五", "後", "碁", "期", "誤", "護", "午"],
        "ざ" => &["座", "雑"],
        "じ" => &[
            "字", "時", "事", "次", "自", "治", "辞", "児", "地", "寺", "路", "持",
        ],
        "ず" => &["図", "頭", "豆"],
        "ぜ" => &["是", "善", "全"],
        "ぞ" => &[],
        "だ" => &["打", "駄", "妥", "蛇"],
        "ぢ" => &["地", "路", "痔"],
        "づ" => &["津", "都"],
        "で" => &["出"],
        "ど" => &["度", "土", "奴", "怒", "努"],
        "ば" => &["場", "馬", "婆", "羽"],
        "び" => &["美", "微", "備", "尾"],
        "ぶ" => &["部", "分", "武", "無", "歩", "舞"],
        "べ" => &["部", "辺"],
        "ぼ" => &["母", "墓", "暮", "簿", "模"],
        "ぱ" => &["派", "波"],
        "ぴ" => &["比", "皮"],
        "ぷ" => &["譜", "歩"],
        "ぺ" => &["頁"],
        "ぽ" => &["歩", "保"],
        "しゃ" => &["社", "車", "者", "写", "舎", "謝", "斜"],
        "しゅ" => &["種", "主", "手", "首", "酒", "朱", "守", "殊"],
        "しょ" => &["書", "所", "署", "初", "諸", "処", "庶", "緒"],
        "ちゃ" => &["茶"],
        "ちゅ" => &["中", "注", "昼"],
        "ちょ" => &["著", "緒", "貯"],
        "きゃ" => &["客", "脚"],
        "きゅ" => &["九", "旧", "急", "級", "球"],
        "きょ" => &["居", "巨", "虚", "許", "挙", "拠"],
        "にゃ" => &[],
        "にゅ" => &["入", "乳"],
        "にょ" => &["女", "如"],
        "ひゃ" => &["百"],
        "ひゅ" => &[],
        "ひょ" => &["表", "票", "評", "豹"],
        "みゃ" => &["脈"],
        "みゅ" => &[],
        "みょ" => &["妙", "明", "名"],
        "りゃ" => &["略"],
        "りゅ" => &["竜", "龍", "流"],
        "りょ" => &["旅", "慮", "虜"],
        "ぎゃ" => &["逆", "虐"],
        "ぎゅ" => &["牛"],
        "ぎょ" => &["魚", "漁", "御"],
        "じゃ" => &["蛇", "邪"],
        "じゅ" => &["樹", "受", "授", "寿", "呪", "需", "儒"],
        "じょ" => &["女", "序", "除", "助", "叙", "徐", "如"],
        "びゃ" => &["白"],
        "びゅ" => &["謬"],
        "びょ" => &["秒", "病", "苗", "描"],
        _ => &[],
    }
}

pub fn single_mora_candidates(hira: &str) -> Vec<MoraCandidate> {
    let mut out = Vec::new();
    let kata = hiragana_to_katakana(hira);
    if kata != hira {
        out.push(MoraCandidate {
            surface: kata.clone(),
            reading: hira.to_string(),
            label: "カタカナ",
            cost: 100,
        });
    }
    out.push(MoraCandidate {
        surface: hira.to_string(),
        reading: hira.to_string(),
        label: "ひらがな",
        cost: 200,
    });
    for (idx, kanji) in common_single_mora_kanji(hira).iter().enumerate() {
        out.push(MoraCandidate {
            surface: (*kanji).to_string(),
            reading: hira.to_string(),
            label: "漢字",
            cost: 300 + (idx as i32) * 40,
        });
    }
    let half = to_halfwidth_katakana(hira);
    if !half.is_empty() && half != kata {
        out.push(MoraCandidate {
            surface: half,
            reading: hira.to_string(),
            label: "半角カタカナ",
            cost: 1800,
        });
    }
    if let Some((small_h, small_k)) = small_kana_variant(hira) {
        out.push(MoraCandidate {
            surface: small_h.to_string(),
            reading: hira.to_string(),
            label: "小書き",
            cost: 2000,
        });
        out.push(MoraCandidate {
            surface: small_k.to_string(),
            reading: hira.to_string(),
            label: "小書きカタカナ",
            cost: 2050,
        });
    }
    out
}
