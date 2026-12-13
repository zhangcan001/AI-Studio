//! Treat loose prompt text and sidecar fields as data; no filesystem or queue actions.
use super::*;

fn strip_bom_and_code_fence(raw: &str) -> &str {
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let body = rest.split_once('\n').map(|(_, b)| b).unwrap_or(rest);
        if let Some(inner) = body.trim_end().strip_suffix("```") {
            return inner.trim();
        }
    }
    trimmed
}

#[derive(Clone, Debug, Default)]
pub(super) struct AutoShotMeta {
    pub(super) number: Option<(u8, u64, u64)>,
    pub(super) list_number: Option<(u8, u64, u64)>,
    pub(super) duration_seconds: Option<i64>,
    pub(super) aspect_ratio: Option<String>,
    pub(super) resolution_preset: Option<String>,
    pub(super) width: Option<i64>,
    pub(super) height: Option<i64>,
    pub(super) ignored_mode_hint: bool,
    pub(super) first_frame: Option<String>,
    pub(super) last_frame: Option<String>,
    pub(super) references: Vec<String>,
    pub(super) notes: Vec<String>,
}

impl AutoShotMeta {
    pub(super) fn has_any(&self) -> bool {
        self.duration_seconds.is_some()
            || self.aspect_ratio.is_some()
            || self.resolution_preset.is_some()
            || self.width.is_some()
            || self.ignored_mode_hint
            || self.first_frame.is_some()
            || self.last_frame.is_some()
            || !self.references.is_empty()
    }
    pub(super) fn merge_from(&mut self, other: AutoShotMeta) {
        if other.duration_seconds.is_some() {
            self.duration_seconds = other.duration_seconds;
        }
        if other.width.is_some() && other.height.is_some() {
            self.width = other.width;
            self.height = other.height;
            self.aspect_ratio = None;
            self.resolution_preset = None;
        } else {
            if other.aspect_ratio.is_some() {
                self.aspect_ratio = other.aspect_ratio;
                self.width = None;
                self.height = None;
            }
            if other.resolution_preset.is_some() {
                self.resolution_preset = other.resolution_preset;
                self.width = None;
                self.height = None;
            }
        }
        if other.ignored_mode_hint {
            self.ignored_mode_hint = true;
        }
        if other.first_frame.is_some() {
            self.first_frame = other.first_frame;
        }
        if other.last_frame.is_some() {
            self.last_frame = other.last_frame;
        }
        for r in other.references {
            if !self.references.contains(&r) {
                self.references.push(r);
            }
        }
        self.notes.extend(other.notes);
    }
}

fn snap_h3_resolution(w: i64, h: i64) -> (i64, i64, bool) {
    if crate::application::product::h3_resolution::is_supported_h3_base_resolution(w, h) {
        return (w, h, false);
    }
    let target_area = (w as f64) * (h as f64);
    let target_ratio = (w as f64) / (h.max(1) as f64);
    let presets = crate::application::product::h3_resolution::h3_base_presets();
    let best = presets.iter().min_by(|a, b| {
        let ra = ((a.width as f64) / (a.height.max(1) as f64) - target_ratio).abs();
        let rb = ((b.width as f64) / (b.height.max(1) as f64) - target_ratio).abs();
        // Prefer presets with matching aspect ratio first, then closest pixel area.
        let ratio_diff = (ra - rb).abs();
        if ratio_diff > 0.05 {
            ra.total_cmp(&rb)
        } else {
            let da = ((a.width as f64) * (a.height as f64) - target_area).abs();
            let db = ((b.width as f64) * (b.height as f64) - target_area).abs();
            da.total_cmp(&db)
        }
    });
    if let Some(p) = best {
        (p.width, p.height, true)
    } else {
        (1344, 768, true)
    }
}

fn extract_wxh(text: &str) -> Option<(i64, i64)> {
    let chars: Vec<char> = text.chars().collect();
    for i in 0..chars.len() {
        if !matches!(chars[i], 'x' | 'X' | '×' | '*') {
            continue;
        }
        if i == 0 || i + 1 >= chars.len() {
            continue;
        }
        let mut l = i;
        while l > 0 && chars[l - 1].is_ascii_digit() {
            l -= 1;
        }
        let mut r = i + 1;
        while r < chars.len() && chars[r].is_ascii_digit() {
            r += 1;
        }
        let w_len = i - l;
        let h_len = r - (i + 1);
        if (3..=4).contains(&w_len) && (3..=4).contains(&h_len) {
            let w_str: String = chars[l..i].iter().collect();
            let h_str: String = chars[i + 1..r].iter().collect();
            if let (Ok(w), Ok(h)) = (w_str.parse::<i64>(), h_str.parse::<i64>()) {
                if (256..=4096).contains(&w) && (256..=4096).contains(&h) {
                    return Some((w, h));
                }
            }
        }
    }
    None
}

fn extract_duration_from_meta(text: &str) -> Option<i64> {
    let lower = text.to_ascii_lowercase();
    for key in ["时长", "duration", "--duration", "--dur"] {
        if let Some(pos) = lower.find(key) {
            let rest = &text[pos + key.len()..];
            let rest = rest
                .trim_start()
                .trim_start_matches([':', '：', '='])
                .trim_start();
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(v) = digits.parse::<i64>() {
                if (1..=60).contains(&v) {
                    return Some(v);
                }
            }
        }
    }
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let prev_ok = i == 0
                || !(chars[i - 1].is_ascii_alphanumeric()
                    || matches!(chars[i - 1], '.' | ':' | '：' | '_' | '/' | '-'));
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            if prev_ok && (1..=2).contains(&(i - start)) {
                let mut j = i;
                while j < chars.len() && chars[j] == ' ' {
                    j += 1;
                }
                let rest: String = chars[j..].iter().take(7).collect();
                let rest_l = rest.to_ascii_lowercase();
                let unit_match = rest.starts_with('秒')
                    || (rest_l.starts_with('s')
                        && !rest_l.chars().nth(1).is_some_and(|c| {
                            c.is_ascii_alphabetic() && !rest_l.starts_with("sec")
                        }))
                    || rest_l.starts_with("sec");
                if unit_match {
                    let digits: String = chars[start..i].iter().collect();
                    if let Ok(v) = digits.parse::<i64>() {
                        if (1..=60).contains(&v) {
                            return Some(v);
                        }
                    }
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

fn split_media_tokens(raw: &str) -> Vec<String> {
    raw.split([',', '，', '、', '+'])
        .map(|s| {
            s.trim()
                .trim_matches(['"', '\'', '`', '「', '」', '《', '》'])
                .trim()
        })
        .filter(|s| !s.is_empty())
        .map(|s| s.replace('\\', "/"))
        .collect()
}

fn parse_meta_text(text: &str) -> AutoShotMeta {
    let mut meta = AutoShotMeta::default();
    let normalized = text
        .replace('：', ":")
        .replace('｜', "|")
        .replace('；', ";");
    // Parse segment-based key: value pairs first so media filenames don't confuse duration/aspect parsing.
    let mut non_media_parts = Vec::new();
    for seg in normalized.split(['|', ';', '\n']) {
        let trimmed = seg.trim();
        if trimmed.is_empty() {
            continue;
        }
        let stripped = trimmed
            .strip_prefix("参数:")
            .or_else(|| trimmed.strip_prefix("设置:"))
            .or_else(|| trimmed.strip_prefix("配置:"))
            .or_else(|| trimmed.strip_prefix("全局:"))
            .or_else(|| trimmed.strip_prefix("默认:"))
            .or_else(|| trimmed.strip_prefix("defaults:"))
            .unwrap_or(trimmed)
            .trim();
        let lower = stripped.to_ascii_lowercase();
        if let Some(val) = stripped
            .strip_prefix("首帧:")
            .or_else(|| stripped.strip_prefix("首帧图:"))
            .or_else(|| {
                lower
                    .starts_with("firstframe:")
                    .then(|| &stripped["firstframe:".len()..])
            })
            .or_else(|| {
                lower
                    .starts_with("first:")
                    .then(|| &stripped["first:".len()..])
            })
        {
            if let Some(tok) = split_media_tokens(val).into_iter().next() {
                meta.first_frame = Some(tok);
            }
        } else if let Some(val) = stripped
            .strip_prefix("尾帧:")
            .or_else(|| stripped.strip_prefix("尾帧图:"))
            .or_else(|| {
                lower
                    .starts_with("lastframe:")
                    .then(|| &stripped["lastframe:".len()..])
            })
            .or_else(|| {
                lower
                    .starts_with("last:")
                    .then(|| &stripped["last:".len()..])
            })
        {
            if let Some(tok) = split_media_tokens(val).into_iter().next() {
                meta.last_frame = Some(tok);
            }
        } else if let Some(val) = stripped
            .strip_prefix("参考图:")
            .or_else(|| stripped.strip_prefix("参考:"))
            .or_else(|| stripped.strip_prefix("图片:"))
            .or_else(|| stripped.strip_prefix("图:"))
            .or_else(|| {
                lower
                    .starts_with("references:")
                    .then(|| &stripped["references:".len()..])
            })
            .or_else(|| {
                lower
                    .starts_with("refs:")
                    .then(|| &stripped["refs:".len()..])
            })
            .or_else(|| lower.starts_with("ref:").then(|| &stripped["ref:".len()..]))
            .or_else(|| {
                lower
                    .starts_with("images:")
                    .then(|| &stripped["images:".len()..])
            })
            .or_else(|| {
                lower
                    .starts_with("image:")
                    .then(|| &stripped["image:".len()..])
            })
        {
            let toks = split_media_tokens(val);
            for tok in toks {
                if !meta.references.contains(&tok) {
                    meta.references.push(tok);
                }
            }
        } else {
            non_media_parts.push(stripped.to_owned());
        }
    }
    // Also parse inline space-separated media tokens inside bracketed tags (e.g. "[6s 16:9 首帧:a.png 尾帧:b.png]")
    let mut clean_scan = Vec::new();
    for part in non_media_parts {
        let mut kept_tokens = Vec::new();
        for token in part.split_whitespace() {
            let tl = token.to_ascii_lowercase();
            if let Some(val) = token
                .strip_prefix("首帧:")
                .or_else(|| tl.starts_with("first:").then(|| &token["first:".len()..]))
            {
                if let Some(f) = split_media_tokens(val).into_iter().next() {
                    meta.first_frame = Some(f);
                }
            } else if let Some(val) = token
                .strip_prefix("尾帧:")
                .or_else(|| tl.starts_with("last:").then(|| &token["last:".len()..]))
            {
                if let Some(f) = split_media_tokens(val).into_iter().next() {
                    meta.last_frame = Some(f);
                }
            } else if let Some(val) = token
                .strip_prefix("参考图:")
                .or_else(|| token.strip_prefix("参考:"))
                .or_else(|| token.strip_prefix("图:"))
                .or_else(|| tl.starts_with("ref:").then(|| &token["ref:".len()..]))
                .or_else(|| tl.starts_with("refs:").then(|| &token["refs:".len()..]))
            {
                for f in split_media_tokens(val) {
                    if !meta.references.contains(&f) {
                        meta.references.push(f);
                    }
                }
            } else {
                kept_tokens.push(token);
            }
        }
        clean_scan.push(kept_tokens.join(" "));
    }
    let joined = clean_scan.join(" | ");
    let lower = joined.to_ascii_lowercase();

    meta.duration_seconds = extract_duration_from_meta(&joined);

    if let Some((w, h)) = extract_wxh(&joined) {
        let (sw, sh, snapped) = snap_h3_resolution(w, h);
        meta.width = Some(sw);
        meta.height = Some(sh);
        if snapped {
            meta.notes.push(format!(
                "分辨率 {w}×{h} 已自动对齐到工作流正式档位 {sw}×{sh}"
            ));
        }
    } else {
        if joined.contains("16:9") || joined.contains("横屏") {
            meta.aspect_ratio = Some("16:9".into());
        } else if joined.contains("9:16") || joined.contains("竖屏") {
            meta.aspect_ratio = Some("9:16".into());
        } else if joined.contains("1:1") || joined.contains("方屏") || joined.contains("正方") {
            meta.aspect_ratio = Some("1:1".into());
        } else if joined.contains("4:3") {
            meta.aspect_ratio = Some("4:3".into());
        } else if joined.contains("3:4") {
            meta.aspect_ratio = Some("3:4".into());
        }

        if lower.contains("1080p")
            || joined.contains("超清")
            || lower.contains("fhd")
            || lower.contains("2.0mp")
        {
            meta.resolution_preset = Some("2.0".into());
        } else if lower.contains("720p")
            || joined.contains("高清")
            || joined.contains("标准")
            || lower.contains("0.98mp")
            || joined.contains("0.98")
        {
            meta.resolution_preset = Some("0.98".into());
        } else if lower.contains("480p")
            || joined.contains("标清")
            || joined.contains("省显存")
            || joined.contains("快速")
            || lower.contains("0.5mp")
            || joined.contains("0.5")
        {
            meta.resolution_preset = Some("0.5".into());
        } else {
            for mp in [
                "2.0", "1.8", "1.5", "1.2", "1.0", "0.9", "0.8", "0.7", "0.6", "0.4", "0.3", "0.2",
            ] {
                if joined.contains(&format!("分辨率:{mp}"))
                    || joined.contains(&format!("分辨率: {mp}"))
                    || lower.contains(&format!("{mp}mp"))
                {
                    meta.resolution_preset = Some(mp.into());
                    break;
                }
            }
        }
    }

    // Video generator and mode are strictly controlled by the software UI / project
    // binding, never by keywords inside prompts. Strip legacy mode hints if present
    // and surface a clear note instead of switching generators.
    if joined.contains("模式:")
        || joined.contains("纯文生")
        || joined.contains("文生")
        || joined.contains("首尾帧")
        || joined.contains("混合参考")
        || joined.contains("参考模式")
        || joined.contains("单图")
        || joined.contains("图生")
        || lower.split_whitespace().any(|w| {
            matches!(
                w,
                "t2v" | "i2v" | "fl2v" | "firstlast" | "ref2va" | "reference"
            ) || w.starts_with("mode:")
        })
    {
        meta.ignored_mode_hint = true;
        meta.notes
            .push("已忽略提示词中的模式/生成器声明：视频生成器统一由软件控制".into());
    }
    meta
}

fn is_meta_line(line: &str) -> bool {
    let t = line.trim().trim_start_matches(['-', '*', '•']).trim();
    let norm = t.replace('：', ":");
    let lower = norm.to_ascii_lowercase();
    const PREFIXES: &[&str] = &[
        "参数:",
        "设置:",
        "配置:",
        "时长:",
        "画幅:",
        "比例:",
        "分辨率:",
        "清晰度:",
        "画质:",
        "模式:",
        "首帧:",
        "首帧图:",
        "尾帧:",
        "尾帧图:",
        "参考图:",
        "参考:",
        "图片:",
        "图:",
        "duration:",
        "aspect:",
        "size:",
        "res:",
        "resolution:",
        "mode:",
        "first:",
        "firstframe:",
        "last:",
        "lastframe:",
        "ref:",
        "refs:",
        "references:",
        "image:",
        "images:",
    ];
    PREFIXES.iter().any(|p| lower.starts_with(p))
}

fn strip_leading_numbering(text: &str) -> &str {
    let trimmed = text.trim();
    for prefix in ["镜头", "分镜", "镜", "Shot", "shot", "SHOT"] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let rest = rest.trim_start().trim_start_matches('#');
            let after_digits = rest.trim_start_matches(|c: char| c.is_ascii_digit());
            if after_digits.len() < rest.len() {
                let after_sep = after_digits.trim_start();
                if let Some(body) = after_sep
                    .strip_prefix(':')
                    .or_else(|| after_sep.strip_prefix('：'))
                    .or_else(|| after_sep.strip_prefix('-'))
                    .or_else(|| after_sep.strip_prefix('—'))
                    .or_else(|| after_sep.strip_prefix('.'))
                {
                    return body.trim();
                }
            }
        }
    }
    let after_digits = trimmed.trim_start_matches(|c: char| c.is_ascii_digit());
    if after_digits.len() < trimmed.len() && (trimmed.len() - after_digits.len()) <= 4 {
        if let Some(body) = after_digits
            .strip_prefix('.')
            .or_else(|| after_digits.strip_prefix(')'))
            .or_else(|| after_digits.strip_prefix('、'))
            .or_else(|| after_digits.strip_prefix(':'))
            .or_else(|| after_digits.strip_prefix('：'))
        {
            let candidate = body.trim();
            if !candidate.is_empty() {
                return candidate;
            }
        }
    }
    trimmed
}

pub(super) fn parse_auto_shot_block(raw: &str) -> (Option<String>, String, AutoShotMeta) {
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return (None, String::new(), AutoShotMeta::default());
    }
    let mut lines: Vec<&str> = trimmed
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let mut title: Option<String> = None;
    if lines.len() >= 2 {
        let first = lines[0];
        let clean_first = first
            .trim_start_matches('#')
            .trim()
            .trim_matches('*')
            .trim();
        let looks_like_heading = first.starts_with('#')
            || (clean_first.chars().count() <= 32
                && (clean_first.starts_with("镜头")
                    || clean_first.starts_with("分镜")
                    || clean_first.starts_with("镜")
                    || clean_first.to_ascii_lowercase().starts_with("shot"))
                && !clean_first.contains('。')
                && !clean_first.contains(','));
        if looks_like_heading && !clean_first.is_empty() {
            title = Some(clean_first.to_owned());
            lines.remove(0);
        }
    }
    let mut meta = AutoShotMeta::default();
    let mut body_lines = Vec::new();
    for line in lines {
        if is_meta_line(line) {
            let m = parse_meta_text(line);
            if m.has_any() {
                meta.merge_from(m);
                continue;
            }
        }
        body_lines.push(line);
    }
    let mut body = body_lines.join("\n").trim().to_owned();
    let stripped = strip_leading_numbering(&body);
    if stripped != body {
        if body.starts_with(|c: char| c.is_ascii_digit()) {
            meta.list_number = shot_number(&body);
        } else {
            meta.number = shot_number(&body);
        }
    }
    body = stripped.to_owned();

    // Check leading bracketed tag block like "[6s 16:9 参考:01.png] prompt..." or "【6秒 竖屏】prompt..."
    for (open, close) in [('[', ']'), ('【', '】')] {
        if let Some(rest) = body.strip_prefix(open) {
            if let Some((inside, after)) = rest.split_once(close) {
                let m = parse_meta_text(inside);
                if m.has_any() {
                    meta.merge_from(m);
                    body = after.trim().to_owned();
                }
            }
        }
    }
    // Check trailing CLI-style flags (--dur 6 --ar 16:9)
    if body.contains("--dur") || body.contains("--ar") || body.contains("--res") {
        let mut kept = Vec::new();
        let tokens: Vec<&str> = body.split_whitespace().collect();
        let mut idx = 0;
        let mut flag_parts = Vec::new();
        while idx < tokens.len() {
            let tl = tokens[idx].to_ascii_lowercase();
            if matches!(tl.as_str(), "--dur" | "--duration" | "--ar" | "--res")
                && idx + 1 < tokens.len()
            {
                flag_parts.push(format!("{} {}", tokens[idx], tokens[idx + 1]));
                idx += 2;
            } else {
                kept.push(tokens[idx]);
                idx += 1;
            }
        }
        if !flag_parts.is_empty() {
            let m = parse_meta_text(&flag_parts.join(" "));
            if m.has_any() {
                meta.merge_from(m);
                body = kept.join(" ");
            }
        }
    }
    (title, body.trim().to_owned(), meta)
}

pub(super) fn split_smart_script(
    raw: &str,
    image_count: usize,
) -> (AutoShotMeta, Vec<(Option<String>, String, AutoShotMeta)>) {
    let text = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut global_meta = AutoShotMeta::default();
    let mut remaining_lines = Vec::new();
    let mut in_header = true;
    for line in text.lines() {
        let t = line.trim();
        if in_header && t.is_empty() {
            continue;
        }
        let norm = t.trim_start_matches('#').trim().replace('：', ":");
        let lower = norm.to_ascii_lowercase();
        if in_header
            && (lower.starts_with("全局:")
                || lower.starts_with("默认:")
                || lower.starts_with("defaults:")
                || lower.starts_with("全局参数:")
                || lower.starts_with("全局默认"))
        {
            let m = parse_meta_text(&norm);
            if m.has_any() {
                global_meta.merge_from(m);
                continue;
            }
        }
        in_header = false;
        remaining_lines.push(line);
    }
    let body = remaining_lines.join("\n").trim().to_owned();
    if body.is_empty() {
        return (global_meta, vec![]);
    }
    let has_md_headings = body
        .lines()
        .filter(|l| {
            let t = l.trim();
            t.starts_with("## ") || t.starts_with("### ")
        })
        .count()
        >= 1;
    let blocks: Vec<String> = if has_md_headings {
        let mut out = Vec::new();
        let mut cur = Vec::new();
        for line in body.lines() {
            let t = line.trim();
            if t == "---" || t == "***" {
                if !cur.is_empty() {
                    out.push(cur.join("\n"));
                    cur.clear();
                }
                continue;
            }
            if (t.starts_with("## ") || t.starts_with("### ")) && !cur.is_empty() {
                out.push(cur.join("\n"));
                cur.clear();
            }
            cur.push(line);
        }
        if !cur.is_empty() {
            out.push(cur.join("\n"));
        }
        out.into_iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect()
    } else {
        let paragraphs: Vec<String> = body
            .split("\n\n")
            .map(|chunk| chunk.trim().to_owned())
            .filter(|s| !s.is_empty() && s != "---")
            .collect();
        let lines: Vec<String> = body
            .lines()
            .map(|l| l.trim().to_owned())
            .filter(|s| !s.is_empty() && s != "---")
            .collect();
        if image_count > 0 && paragraphs.len() == image_count {
            paragraphs
        } else if image_count > 0 && lines.len() == image_count {
            lines
        } else if paragraphs.len() == 1 && lines.len() > 1 {
            lines
        } else {
            paragraphs
        }
    };
    let shots = blocks
        .into_iter()
        .map(|b| parse_auto_shot_block(&b))
        .filter(|(_, p, m)| !p.is_empty() || m.has_any())
        .collect();
    (global_meta, shots)
}

fn resolve_image_hint(hint: &str, images: &[String]) -> Result<String, ImportFailure> {
    let clean = hint.trim().replace('\\', "/");
    if let Some(path) = images.iter().find(|path| **path == clean) {
        return Ok(path.clone());
    }
    let paths: Vec<_> = images
        .iter()
        .filter(|path| {
            let path = Path::new(path);
            path.to_str()
                .is_some_and(|value| value.eq_ignore_ascii_case(&clean))
                || [path.file_name(), path.file_stem()]
                    .into_iter()
                    .flatten()
                    .any(|part| {
                        part.to_str()
                            .is_some_and(|value| value.eq_ignore_ascii_case(&clean))
                    })
        })
        .collect();
    match paths.as_slice() {
        [] => Ok(clean),
        [path] => Ok((*path).clone()),
        _ => Err(failure(
            "INVALID_MANIFEST",
            format!(
                "图片「{clean}」匹配多个文件，请填写相对路径：{}",
                paths.into_iter().cloned().collect::<Vec<_>>().join("、")
            ),
        )),
    }
}

pub(super) fn resolve_auto_media(
    meta: &mut AutoShotMeta,
    images: &[String],
) -> Result<(), ImportFailure> {
    for path in meta
        .first_frame
        .iter_mut()
        .chain(meta.last_frame.iter_mut())
        .chain(meta.references.iter_mut())
    {
        *path = resolve_image_hint(path, images)?;
    }
    Ok(())
}

pub(super) fn has_auto_media(meta: &AutoShotMeta) -> bool {
    meta.first_frame.is_some() || meta.last_frame.is_some() || !meta.references.is_empty()
}

pub(super) fn parse_auto_json_prompts(
    raw: &str,
) -> Option<(AutoShotMeta, Vec<(Option<String>, String, AutoShotMeta)>)> {
    let cleaned = strip_bom_and_code_fence(raw);
    let value: serde_json::Value = serde_json::from_str(cleaned).ok()?;
    let items = match &value {
        serde_json::Value::Array(arr) => arr.as_slice(),
        serde_json::Value::Object(map) => map
            .get("shots")
            .or_else(|| map.get("items"))
            .or_else(|| map.get("prompts"))
            .and_then(|v| v.as_array())
            .map(|a| a.as_slice())?,
        _ => return None,
    };
    let mut out = Vec::new();
    for item in items {
        match item {
            serde_json::Value::String(s) if !s.trim().is_empty() => {
                out.push(parse_auto_shot_block(s));
            }
            serde_json::Value::Object(obj) => {
                let prompt_raw = obj
                    .get("prompt")
                    .or_else(|| obj.get("description"))
                    .or_else(|| obj.get("text"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())?;
                let (parsed_title, clean_prompt, mut meta) = parse_auto_shot_block(prompt_raw);
                let name = obj
                    .get("name")
                    .or_else(|| obj.get("title"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .or(parsed_title);
                if let Some(d) = obj
                    .get("durationSeconds")
                    .or_else(|| obj.get("duration"))
                    .and_then(|v| v.as_i64())
                {
                    meta.duration_seconds = Some(d);
                }
                if let Some(ar) = obj
                    .get("aspectRatio")
                    .or_else(|| obj.get("aspect"))
                    .and_then(|v| v.as_str())
                {
                    meta.aspect_ratio = Some(ar.trim().to_owned());
                }
                if let Some(rp) = obj
                    .get("resolutionPreset")
                    .or_else(|| obj.get("resolution"))
                    .and_then(|v| v.as_str())
                {
                    let m2 = parse_meta_text(rp);
                    meta.merge_from(m2);
                }
                if let (Some(w), Some(h)) = (
                    obj.get("width").and_then(|v| v.as_i64()),
                    obj.get("height").and_then(|v| v.as_i64()),
                ) {
                    let (sw, sh, snapped) = snap_h3_resolution(w, h);
                    meta.width = Some(sw);
                    meta.height = Some(sh);
                    meta.aspect_ratio = None;
                    meta.resolution_preset = None;
                    if snapped {
                        meta.notes
                            .push(format!("分辨率 {w}×{h} 已自动对齐到 {sw}×{sh}"));
                    }
                }
                if let Some(ff) = obj
                    .get("firstFrame")
                    .or_else(|| obj.get("first_frame"))
                    .or_else(|| obj.get("image"))
                    .or_else(|| obj.get("file"))
                    .or_else(|| obj.get("filename"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().replace('\\', "/"))
                    .filter(|s| !s.is_empty())
                {
                    meta.first_frame = Some(ff);
                }
                if let Some(lf) = obj
                    .get("lastFrame")
                    .or_else(|| obj.get("last_frame"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().replace('\\', "/"))
                    .filter(|s| !s.is_empty())
                {
                    meta.last_frame = Some(lf);
                }
                if let Some(refs) = obj.get("references").and_then(|v| v.as_array()) {
                    for r in refs {
                        if let Some(s) = r
                            .as_str()
                            .map(|v| v.trim().replace('\\', "/"))
                            .filter(|v| !v.is_empty())
                        {
                            if !meta.references.contains(&s) {
                                meta.references.push(s);
                            }
                        }
                    }
                }
                meta.number = obj
                    .get("id")
                    .and_then(|id| id.as_str())
                    .and_then(shot_number)
                    .or(meta.number);
                out.push((name, clean_prompt, meta));
            }
            _ => return None,
        }
    }
    (!out.is_empty()).then_some((AutoShotMeta::default(), out))
}
