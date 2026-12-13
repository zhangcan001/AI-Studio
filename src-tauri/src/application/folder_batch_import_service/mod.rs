mod script_parse;
use script_parse::{
    has_auto_media, parse_auto_json_prompts, parse_auto_shot_block, resolve_auto_media,
    split_smart_script, AutoShotMeta,
};
mod selection;
use super::folder_import_journal::{
    FolderImportJournal, ImportReservation, UnfinishedFolderImport,
};
use super::source_asset_import_service::{self, SourceMediaKind};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const MAX_PROMPT_CHARS: usize = 8_000;
// Allow 500 full 8,000-scalar UTF-8 prompts plus metadata. Keep a bounded read.
const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SHOTS: usize = 500;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    FirstLast,
    Reference,
    Image,
    Text,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Generator {
    pub workflow_version_id: String,
    pub recipe_id: String,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Parameters {
    pub stage: Option<String>,
    pub mode: Option<Mode>,
    pub duration_seconds: Option<i64>,
    pub aspect_ratio: Option<String>,
    pub resolution_preset: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub seed: Option<u64>,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManifestShot {
    pub id: Option<String>,
    pub name: Option<String>,
    pub mode: Option<Mode>,
    /// Optional per-shot generator override (e.g. route action/dialogue shots to specialized H3 recipes).
    #[serde(default)]
    pub generator: Option<Generator>,
    /// Shot description (detailed_description body); `description` is accepted as an alias.
    #[serde(alias = "description")]
    pub prompt: String,
    /// Optional writer sections of the H3 Ref2VA prompt (English).
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub soundscape: Option<String>,
    #[serde(default)]
    pub music: Option<String>,
    pub first_frame: Option<String>,
    pub last_frame: Option<String>,
    #[serde(default)]
    pub references: Vec<String>,
    #[serde(default)]
    pub reference_videos: Vec<String>,
    #[serde(default)]
    pub reference_audios: Vec<String>,
    #[serde(default)]
    pub characters: Vec<String>,
    /// 构图用途: name of the composition entity governing the opening frame.
    #[serde(default)]
    pub opening_composition: Option<String>,
    /// 构图用途: name of the composition entity governing the final frame.
    #[serde(default)]
    pub ending_composition: Option<String>,
    pub duration_seconds: Option<i64>,
    pub aspect_ratio: Option<String>,
    pub resolution_preset: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub seed: Option<u64>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManifestEntity {
    pub name: String,
    pub kind: Option<String>,
    /// Entity appearance text; `appearanceEn` is accepted as an alias.
    #[serde(alias = "appearanceEn")]
    pub description: Option<String>,
    pub images: Vec<String>,
    pub cover: Option<String>,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueueOptions {
    pub create: Option<bool>,
    pub name: Option<String>,
    pub auto_start: Option<bool>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub format: String,
    pub version: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot_order: Option<ManifestShotOrder>,
    pub generators: BTreeMap<Mode, Generator>,
    #[serde(default)]
    pub defaults: Parameters,
    #[serde(default)]
    pub characters: Vec<ManifestEntity>,
    pub shots: Vec<ManifestShot>,
    #[serde(default)]
    pub queue: QueueOptions,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ManifestShotOrder {
    Numbered,
    Manifest,
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportFailure {
    pub stage: String,
    pub code: String,
    pub message: String,
}
impl std::fmt::Display for ImportFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for ImportFailure {}
pub(crate) fn failure(code: &str, message: impl Into<String>) -> ImportFailure {
    ImportFailure {
        stage: "PREVIEW".into(),
        code: code.into(),
        message: message.into(),
    }
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub row_key: String,
    pub selection_key: String,
    pub row_number: usize,
    pub manifest_id: Option<String>,
    pub mode: Mode,
    pub name: String,
    pub prompt_preview: String,
    pub prompt: String,
    pub duration_seconds: i64,
    pub width: i64,
    pub height: i64,
    #[serde(skip)]
    pub seed: Option<u64>,
    pub seed_preview: Option<String>,
    #[serde(skip)]
    pub generator: Option<Generator>,
    pub generator_label: String,
    pub first_frame: Option<String>,
    pub last_frame: Option<String>,
    pub reference_count: usize,
    pub entity_names: Vec<String>,
    pub opening_composition: Option<String>,
    pub ending_composition: Option<String>,
    pub prompt_sections: crate::domain::story_entity::ShotPromptSections,
    pub reference_preview: Vec<String>,
    #[serde(skip)]
    pub references: Vec<String>,
    pub reference_videos: Vec<String>,
    pub reference_audios: Vec<String>,
    pub errors: Vec<crate::application::shot_bulk_service::BulkIssue>,
    pub warnings: Vec<crate::application::shot_bulk_service::BulkIssue>,
}
// Only explicit shot labels are eligible. Never sort by numbers in prompt prose.
fn shot_number(label: &str) -> Option<(u8, u64, u64)> {
    fn number_prefix(value: &str) -> Option<(u64, &str)> {
        let digits = value.bytes().take_while(u8::is_ascii_digit).count();
        (digits > 0).then_some(())?;
        Some((value[..digits].parse().ok()?, &value[digits..]))
    }

    fn ends_label(tail: &str) -> bool {
        tail.chars()
            .next()
            .is_none_or(|c| c.is_whitespace() || ".·、_-)）：:".contains(c))
    }

    let label = label.trim();
    for (prefix, family) in [('E', 1), ('S', 2)] {
        if let Some(group) = label
            .strip_prefix(prefix)
            .or_else(|| label.strip_prefix(prefix.to_ascii_lowercase()))
        {
            if let Some((group, shot)) = number_prefix(group) {
                if let Some((shot, tail)) = shot.strip_prefix('-').and_then(number_prefix) {
                    if ends_label(tail) {
                        return Some((family, group, shot));
                    }
                }
            }
        }
    }
    let digits = ["镜头", "分镜", "镜"]
        .into_iter()
        .find_map(|prefix| label.strip_prefix(prefix))
        .or_else(|| {
            label
                .get(..4)
                .filter(|prefix| prefix.eq_ignore_ascii_case("shot"))
                .and_then(|_| label.get(4..))
        })
        .unwrap_or(label)
        .trim_start();
    let (shot, tail) = number_prefix(digits.trim_start_matches('#'))?;
    // A decimal measurement (e.g. "1.5s") is not a shot label.
    (ends_label(tail)
        && !tail
            .strip_prefix('.')
            .is_some_and(|s| s.as_bytes().first().is_some_and(u8::is_ascii_digit)))
    .then_some((0, 0, shot))
}

fn order_numbered_shots(shots: &mut [ManifestShot]) -> bool {
    let key = |shot: &ManifestShot| {
        shot.id
            .as_deref()
            .and_then(shot_number)
            .or_else(|| shot.name.as_deref().and_then(shot_number))
    };
    let Some(keys) = shots.iter().map(key).collect::<Option<Vec<_>>>() else {
        return false;
    };
    let Some(first) = keys.first() else {
        return false;
    };
    if keys.iter().any(|key| key.0 != first.0)
        || keys.iter().collect::<BTreeSet<_>>().len() != keys.len()
        || keys.windows(2).all(|pair| pair[0] < pair[1])
    {
        // Missing, mixed or duplicate numbering: preserve the package's own order.
        return false;
    }
    shots.sort_by_cached_key(key);
    true
}

type AutoEntry = (Option<String>, String, AutoShotMeta);

/// Match the complete numbered script or the subset left by sidecars. A
/// sidecar overrides its own slot, so it never shifts the next shot.
fn pair_script(
    images: &[String],
    mut slots: Vec<Option<AutoEntry>>,
    entries: Vec<AutoEntry>,
    warnings: &mut Vec<String>,
) -> Result<Vec<Option<AutoEntry>>, ImportFailure> {
    let positions = pair_script_positions(images, &slots, &entries, warnings)?;
    for (index, entry) in positions.into_iter().zip(entries) {
        slots[index].get_or_insert(entry);
    }
    Ok(slots)
}

fn pair_script_positions(
    images: &[String],
    slots: &[Option<AutoEntry>],
    entries: &[AutoEntry],
    warnings: &mut Vec<String>,
) -> Result<Vec<usize>, ImportFailure> {
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    let missing = slots.iter().filter(|entry| entry.is_none()).count();
    let full = entries.len() == images.len();
    let ambiguous = || {
        failure(
                "INVALID_MANIFEST",
                format!(
                    "有 {} 张图片、{} 个独立提示词和 {} 条公共提示词，无法唯一配对。请核对编号、重复项和多余条目，或在清单中指定图片。",
                    images.len(), images.len() - missing, entries.len()
                ),
            )
    };
    let targets: Vec<_> = slots
        .iter()
        .enumerate()
        .filter_map(|(i, slot)| (full || slot.is_none()).then_some(i))
        .collect();
    let image_keys: Vec<_> = targets
        .iter()
        .map(|&i| {
            Path::new(&images[i])
                .file_stem()?
                .to_str()
                .and_then(shot_number)
        })
        .collect();
    // A consecutively enumerated list may describe just the gaps (1, 2 for images 1, 10).
    // Out-of-order numeric prefixes are shot IDs and must not be discarded.
    let enumerated = entries
        .iter()
        .enumerate()
        .all(|(i, (_, _, meta))| meta.list_number == Some((0, 0, i as u64 + 1)));
    let mut labels = Vec::with_capacity(entries.len());
    for (name, _, meta) in entries {
        let label = name.as_deref().and_then(shot_number);
        if matches!((label, meta.number), (Some(a), Some(b)) if a != b) {
            return Err(ambiguous());
        }
        let number = label.or(meta.number);
        labels.push(if enumerated {
            number
        } else {
            number.or(meta.list_number)
        });
    }
    let mut positions = targets;
    if image_keys.iter().any(Option::is_some) && labels.iter().any(Option::is_some) {
        let mut by_number = BTreeMap::new();
        for (key, &index) in image_keys.into_iter().zip(&positions) {
            if by_number
                .insert(key.ok_or_else(ambiguous)?, index)
                .is_some()
            {
                return Err(ambiguous());
            }
        }
        positions = labels
            .into_iter()
            .map(|key| {
                by_number
                    .remove(&key.ok_or_else(ambiguous)?)
                    .ok_or_else(ambiguous)
            })
            .collect::<Result<_, _>>()?;
    } else if entries.len() > missing && !full {
        return Err(ambiguous());
    }
    if full && missing < images.len() {
        warnings.push(format!(
            "{} 条公共提示词已由同名独立 TXT 覆盖。",
            images.len() - missing
        ));
    }
    Ok(positions)
}

pub(crate) fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub(crate) fn safe_relative_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains(['\\', ':', '\0'])
        && path
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..")
}
fn file_extension(path: &str) -> Option<String> {
    Path::new(path)
        .extension()?
        .to_str()
        .map(str::to_ascii_lowercase)
}

fn media_kind_for_path(path: &str) -> Option<SourceMediaKind> {
    let ext = file_extension(path)?;
    match ext.as_str() {
        "wav" | "mp3" | "flac" | "ogg" | "m4a" | "aac" => Some(SourceMediaKind::Audio),
        "mp4" | "mov" | "webm" | "mkv" => Some(SourceMediaKind::Video),
        _ => None,
    }
}
/// Names the offending manifest field and its position; validation is unchanged.
pub(crate) fn manifest_error_message(error: &serde_json::Error) -> String {
    let text = error.to_string();
    let field = |marker: &str| {
        text.split_once(marker)
            .and_then(|(_, rest)| rest.split_once('`'))
            .map(|(name, _)| name.to_owned())
    };
    let position = if error.line() > 0 {
        format!("（第 {} 行第 {} 列）", error.line(), error.column())
    } else {
        String::new()
    };
    if let Some(name) = field("missing field `") {
        format!("清单缺少必填字段 {name}{position}")
    } else if let Some(name) = field("unknown field `") {
        format!("清单含未知字段 {name}{position}")
    } else if let Some(name) = field("unknown variant `") {
        format!("清单含无法识别的取值 {name}{position}")
    } else if error.is_syntax() || error.is_eof() {
        format!("清单不是有效的 JSON{position}")
    } else {
        format!("清单字段类型或取值不正确{position}")
    }
}
pub(crate) fn parse_manifest(bytes: &[u8]) -> Result<Manifest, ImportFailure> {
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(failure(
            "SCAN_LIMIT_EXCEEDED",
            "清单最大为 16 MiB，请拆分后再导入",
        ));
    }
    let manifest: Manifest = serde_json::from_slice(bytes)
        .map_err(|error| failure("INVALID_MANIFEST", manifest_error_message(&error)))?;
    if manifest.format != "ai-studio-shot-batch" || manifest.version != 1 {
        return Err(failure(
            "UNSUPPORTED_VERSION",
            "仅支持 ai-studio-shot-batch version 1",
        ));
    }
    if manifest.queue.name.as_ref().is_some_and(|name| {
        name.trim().is_empty()
            || name.trim().chars().count() > 120
            || name.contains(['\0', '\n', '\r'])
    }) {
        return Err(failure(
            "INVALID_MANIFEST",
            "批次名称必须为1–120字且不能含换行或 NUL",
        ));
    }
    if manifest.name.trim().is_empty()
        || manifest.shots.is_empty()
        || manifest.shots.len() > MAX_SHOTS
        || manifest.characters.len() > 100
    {
        return Err(failure(
            "INVALID_MANIFEST",
            "清单需要名称、1–500 个镜头，实体最多 100 个",
        ));
    }
    if manifest
        .defaults
        .stage
        .as_deref()
        .is_some_and(|s| s != "video")
    {
        return Err(failure("INVALID_MANIFEST", "仅支持 video 阶段"));
    }
    let mut names = BTreeSet::new();
    for entity in &manifest.characters {
        if entity.name.trim().is_empty()
            || entity.name.trim() != entity.name
            || !names.insert(entity.name.to_lowercase())
            || entity.images.is_empty()
            || entity.images.iter().collect::<BTreeSet<_>>().len() != entity.images.len()
            || entity
                .kind
                .as_deref()
                .is_some_and(|k| !matches!(k, "character" | "scene" | "prop" | "composition"))
            || entity
                .cover
                .as_ref()
                .is_some_and(|p| !entity.images.contains(p))
        {
            return Err(failure(
                "INVALID_MANIFEST",
                "实体名称、类型、图片或封面无效/重复",
            ));
        }
    }
    let mut ids = BTreeSet::new();
    if manifest
        .shots
        .iter()
        .filter_map(|s| s.id.as_ref())
        .any(|id| id.trim().is_empty() || !ids.insert(id))
    {
        return Err(failure("INVALID_MANIFEST", "镜头 id 必须非空且唯一"));
    }
    if manifest
        .shots
        .iter()
        .any(|shot| shot.characters.iter().collect::<BTreeSet<_>>().len() != shot.characters.len())
    {
        return Err(failure(
            "INVALID_MANIFEST",
            "同一镜头的 characters 不能重复声明同一实体",
        ));
    }
    Ok(manifest)
}
fn resolution(defaults: &Parameters, shot: &ManifestShot) -> Result<(i64, i64), ImportFailure> {
    let bad = || {
        failure(
            "RESOLUTION_UNSUPPORTED",
            "请选择正式 MP 档位和画幅，或完整精确宽高；同层两种写法不能混用",
        )
    };
    if (defaults.width.is_some() || defaults.height.is_some())
        && (defaults.aspect_ratio.is_some() || defaults.resolution_preset.is_some())
    {
        return Err(bad());
    }
    let explicit = shot.width.is_some() || shot.height.is_some();
    if explicit && (shot.aspect_ratio.is_some() || shot.resolution_preset.is_some()) {
        return Err(bad());
    }
    let pair = if explicit {
        shot.width.zip(shot.height)
    } else if shot.aspect_ratio.is_none()
        && shot.resolution_preset.is_none()
        && (defaults.width.is_some() || defaults.height.is_some())
    {
        defaults.width.zip(defaults.height)
    } else {
        let tag = shot
            .resolution_preset
            .as_deref()
            .or(defaults.resolution_preset.as_deref())
            .unwrap_or("0.98");
        let aspect = shot
            .aspect_ratio
            .as_deref()
            .or(defaults.aspect_ratio.as_deref())
            .unwrap_or("16:9");
        let id = format!("mp-{}-{}", tag.replace('.', "_"), aspect.replace(':', "x"));
        super::product::h3_resolution::h3_base_presets()
            .iter()
            .find(|p| p.id == id)
            .map(|p| (p.width, p.height))
    };
    pair.filter(|(w, h)| super::product::h3_resolution::is_supported_h3_base_resolution(*w, *h))
        .ok_or_else(bad)
}
pub(crate) fn normalize(
    manifest: &Manifest,
    suffix: Option<&str>,
    existing_names: &[String],
) -> Vec<Row> {
    let mut names: BTreeSet<_> = existing_names
        .iter()
        .map(|n| n.trim().to_lowercase())
        .collect();
    manifest
        .shots
        .iter()
        .enumerate()
        .map(|(index, shot)| {
            let mut errors = Vec::new();
            let mode = shot
                .mode
                .clone()
                .or(manifest.defaults.mode.clone())
                .unwrap_or_else(|| {
                    errors.push(failure(
                        "MODE_MISMATCH",
                        "每行必须指定 mode 或 defaults.mode",
                    ));
                    Mode::Image
                });
            let source_name = shot
                .name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{} S{:02}", manifest.name.trim(), index + 1));
            let name = format!("{source_name}{}", suffix.unwrap_or(""));
            let selection_key = sha(&serde_json::to_vec(&(shot.id.as_deref(), source_name))
                .expect("serializable shot identity"));
            if !names.insert(name.trim().to_lowercase()) {
                errors.push(failure(
                    "DUPLICATE_SHOT_NAME",
                    "存在同名镜头；可填写后缀并重新校验",
                ));
            }
            if shot.prompt.trim().is_empty() || shot.prompt.chars().count() > MAX_PROMPT_CHARS {
                errors.push(failure(
                    "INVALID_MANIFEST",
                    format!("提示词应为 1–{MAX_PROMPT_CHARS} 字"),
                ));
            }
            let generator = shot
                .generator
                .clone()
                .or_else(|| manifest.generators.get(&mode).cloned());
            if generator.as_ref().is_none_or(|g| {
                g.workflow_version_id.trim().is_empty() || g.recipe_id.trim().is_empty()
            }) {
                errors.push(failure(
                    "GENERATOR_UNAVAILABLE",
                    "需要该模式准确的 WorkflowVersion + Recipe",
                ));
            }
            let prompt_sections = crate::domain::story_entity::ShotPromptSections {
                style: shot.style.clone(),
                summary: shot.summary.clone(),
                soundscape: shot.soundscape.clone(),
                music: shot.music.clone(),
            }
            .normalized();
            let has_at = shot.prompt.contains('@');
            let valid = match mode {
                Mode::FirstLast => {
                    shot.first_frame.is_some()
                        && shot.last_frame.is_some()
                        && shot.references.is_empty()
                        && shot.reference_videos.is_empty()
                        && shot.reference_audios.is_empty()
                        && shot.characters.is_empty()
                        && !has_at
                }
                Mode::Image => {
                    shot.first_frame.is_some()
                        && shot.last_frame.is_none()
                        && shot.references.is_empty()
                        && shot.reference_videos.is_empty()
                        && shot.reference_audios.is_empty()
                        && shot.characters.is_empty()
                        && !has_at
                }
                Mode::Text => {
                    shot.first_frame.is_none()
                        && shot.last_frame.is_none()
                        && shot.references.is_empty()
                        && shot.reference_videos.is_empty()
                        && shot.reference_audios.is_empty()
                        && shot.characters.is_empty()
                        && !has_at
                }
                Mode::Reference => {
                    shot.first_frame.is_none()
                        && shot.last_frame.is_none()
                        && (!shot.references.is_empty()
                            || !shot.reference_videos.is_empty()
                            || super::shot_video_input_service::ref2va_prompt_texts(
                                &shot.prompt,
                                &prompt_sections,
                            )
                            .any(|text| text.contains('@')))
                }
            };
            if !valid {
                errors.push(failure(
                    "MODE_MISMATCH",
                    "输入字段与声明模式不一致或缺少必需输入",
                ));
            }
            let has_usage = shot.opening_composition.is_some() || shot.ending_composition.is_some();
            if has_usage && mode != Mode::Reference {
                errors.push(failure(
                    "COMPOSITION_USAGE_MODE",
                    "开场构图/结尾构图仅适用于混合参考模式的镜头",
                ));
            }
            if let (Some(opening), Some(ending)) =
                (&shot.opening_composition, &shot.ending_composition)
            {
                if opening.trim().to_lowercase() == ending.trim().to_lowercase() {
                    errors.push(failure(
                        "COMPOSITION_USAGE_SAME",
                        "开场构图与结尾构图不能是同一构图",
                    ));
                }
            }
            if shot
                .first_frame
                .iter()
                .chain(shot.last_frame.iter())
                .chain(shot.references.iter())
                .chain(shot.reference_videos.iter())
                .chain(shot.reference_audios.iter())
                .any(|p| !safe_relative_path(p))
            {
                errors.push(failure("PATH_OUTSIDE_ROOT", "仅接受根目录内安全的相对路径"));
            }
            let duration = shot
                .duration_seconds
                .or(manifest.defaults.duration_seconds)
                .unwrap_or(5);
            if duration > super::product::h3_resolution::MAX_SHOT_DURATION_SECONDS {
                errors.push(failure(
                    "DURATION_TOO_LONG",
                    super::product::h3_resolution::SHOT_DURATION_LIMIT_MESSAGE,
                ));
            } else if duration < 1 {
                errors.push(failure(
                    "DURATION_OUT_OF_RANGE",
                    "时长应为 1–11 的整数，且仍需通过 Recipe 正式限制",
                ));
            }
            let (width, height) = resolution(&manifest.defaults, shot).unwrap_or_else(|e| {
                errors.push(e);
                (0, 0)
            });
            Row {
                row_key: format!(
                    "r{}-{}",
                    index + 1,
                    &sha(&serde_json::to_vec(shot).expect("serializable shot"))[..8]
                ),
                selection_key,
                row_number: index + 1,
                manifest_id: shot.id.clone(),
                mode,
                name,
                prompt_preview: shot.prompt.chars().take(240).collect(),
                prompt: shot.prompt.clone(),
                reference_preview: Vec::new(),
                prompt_sections,
                duration_seconds: duration,
                width,
                height,
                seed: shot.seed.or(manifest.defaults.seed),
                seed_preview: shot
                    .seed
                    .or(manifest.defaults.seed)
                    .map(|seed| seed.to_string()),
                generator_label: generator
                    .as_ref()
                    .map(|g| format!("{} / {}", g.workflow_version_id, g.recipe_id))
                    .unwrap_or_default(),
                generator,
                first_frame: shot.first_frame.clone(),
                last_frame: shot.last_frame.clone(),
                reference_count: shot.references.len(),
                entity_names: shot.characters.clone(),
                opening_composition: shot.opening_composition.clone(),
                ending_composition: shot.ending_composition.clone(),
                references: shot.references.clone(),
                reference_videos: shot.reference_videos.clone(),
                reference_audios: shot.reference_audios.clone(),
                errors: errors
                    .into_iter()
                    .map(|e| crate::application::shot_bulk_service::BulkIssue {
                        code: e.code,
                        message: e.message,
                        row_number: Some(index + 1),
                        shot_id: None,
                    })
                    .collect(),
                warnings: Vec::new(),
            }
        })
        .collect()
}

use crate::application::{
    generation_service::NewGenerationAdmission,
    ports::{
        AssetRepository, Clock, GenerationDefinitionRepository, ProjectRepository,
        ShotBulkRepository,
    },
    story_entity_service::StoryEntityService,
};
use crate::domain::story_entity::StoryEntity;
use std::{
    collections::HashMap,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::Mutex;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreviewOptions {
    pub name_suffix: Option<String>,
    pub legacy: Option<LegacyDefaults>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LegacyDefaults {
    pub selection_ref: String,
    pub duration_seconds: i64,
    pub width: i64,
    pub height: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyImageRow {
    image: String,
    prompt: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyReferenceRow {
    #[serde(default)]
    images: Vec<String>,
    #[serde(default)]
    videos: Vec<String>,
    #[serde(default)]
    audios: Vec<String>,
    prompt: String,
}
fn legacy_manifest(
    bytes: &[u8],
    source: &str,
    options: &PreviewOptions,
) -> Result<Manifest, ImportFailure> {
    let mode = if source == "h3-batch" {
        Mode::Image
    } else {
        Mode::Reference
    };
    let rows: Vec<(Option<String>, Vec<String>, String)> = if mode == Mode::Image {
        let rows: Vec<LegacyImageRow> = serde_json::from_slice(bytes)
            .map_err(|_| failure("INVALID_MANIFEST", "旧版 h3-batch 清单格式无效"))?;
        rows.into_iter()
            .map(|r| (Some(r.image), vec![], r.prompt))
            .collect()
    } else {
        let rows: Vec<LegacyReferenceRow> = serde_json::from_slice(bytes)
            .map_err(|_| failure("INVALID_MANIFEST", "旧版 h3-omni-batch 清单格式无效"))?;
        if rows
            .iter()
            .any(|r| !r.videos.is_empty() || !r.audios.is_empty())
        {
            return Err(failure(
                "UNSUPPORTED_LEGACY_MEDIA",
                "旧版导入暂不支持视频/音频参考；不会忽略这些素材",
            ));
        }
        rows.into_iter()
            .map(|r| (None, r.images, r.prompt))
            .collect()
    };
    let mut generators = BTreeMap::new();
    let mut defaults = Parameters {
        mode: Some(mode.clone()),
        ..Default::default()
    };
    if let Some(selected) = &options.legacy {
        let pair =
            super::product::selection_ref::ExactGeneratorSelection::decode(&selected.selection_ref)
                .map_err(|_| {
                    failure(
                        "GENERATOR_UNAVAILABLE",
                        "请选择正式生成器，不能由名称猜测身份",
                    )
                })?;
        generators.insert(
            mode.clone(),
            Generator {
                workflow_version_id: pair.workflow_version_id,
                recipe_id: pair.recipe_id,
            },
        );
        defaults.duration_seconds = Some(selected.duration_seconds);
        defaults.width = Some(selected.width);
        defaults.height = Some(selected.height);
    }
    let manifest = Manifest {
        format: "ai-studio-shot-batch".into(),
        version: 1,
        name: "旧版 H3 分镜导入".into(),
        shot_order: None,
        generators,
        defaults,
        characters: vec![],
        queue: QueueOptions::default(),
        shots: rows
            .into_iter()
            .enumerate()
            .map(|(i, (first, references, prompt))| ManifestShot {
                id: None,
                name: Some(format!("镜头 {:03}", i + 1)),
                mode: Some(mode.clone()),
                generator: None,
                prompt,
                style: None,
                summary: None,
                soundscape: None,
                music: None,
                first_frame: first,
                last_frame: None,
                references,
                reference_videos: vec![],
                reference_audios: vec![],
                characters: vec![],
                opening_composition: None,
                ending_composition: None,
                duration_seconds: None,
                aspect_ratio: None,
                resolution_preset: None,
                width: None,
                height: None,
                seed: None,
            })
            .collect(),
    };
    parse_manifest(
        &serde_json::to_vec(&manifest)
            .map_err(|_| failure("INVALID_MANIFEST", "旧版清单转换失败"))?,
    )
}

fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ia = a.chars().peekable();
    let mut ib = b.chars().peekable();
    loop {
        match (ia.peek(), ib.peek()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(&ca), Some(&cb)) if ca.is_ascii_digit() && cb.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(&c) = ia.peek() {
                    if c.is_ascii_digit() {
                        na.push(c);
                        ia.next();
                    } else {
                        break;
                    }
                }
                let mut nb = String::new();
                while let Some(&c) = ib.peek() {
                    if c.is_ascii_digit() {
                        nb.push(c);
                        ib.next();
                    } else {
                        break;
                    }
                }
                let za = na.trim_start_matches('0');
                let zb = nb.trim_start_matches('0');
                let ord = za
                    .len()
                    .cmp(&zb.len())
                    .then_with(|| za.cmp(zb))
                    .then_with(|| na.len().cmp(&nb.len()));
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            (Some(&ca), Some(&cb)) => {
                let ord = ca.to_ascii_lowercase().cmp(&cb.to_ascii_lowercase());
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
                ia.next();
                ib.next();
            }
        }
    }
}

fn find_auto_prompt_file(root: &Path, sidecar_names: &BTreeSet<String>) -> Option<(String, bool)> {
    let entries = std::fs::read_dir(root).ok()?;
    let mut json_files: Vec<String> = Vec::new();
    let mut text_files: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || !safe_relative_path(&name) {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".json")
            && !matches!(
                lower.as_str(),
                "manifest.json" | "h3-batch.json" | "h3-omni-batch.json"
            )
        {
            json_files.push(name);
        } else if (lower.ends_with(".txt") || lower.ends_with(".md"))
            && !sidecar_names.contains(&lower)
        {
            text_files.push(name);
        }
    }
    json_files.sort_by(|a, b| natural_cmp(a, b));
    text_files.sort_by(|a, b| natural_cmp(a, b));
    const JSON_PRIORITY: &[&str] = &[
        "prompts.json",
        "shots.json",
        "storyboard.json",
        "提示词.json",
        "分镜.json",
    ];
    for wanted in JSON_PRIORITY {
        if let Some(found) = json_files.iter().find(|n| n.eq_ignore_ascii_case(wanted)) {
            return Some((found.clone(), true));
        }
    }
    const TEXT_PRIORITY: &[&str] = &[
        "prompts.txt",
        "prompt.txt",
        "shots.txt",
        "storyboard.txt",
        "提示词.txt",
        "分镜.txt",
        "prompts.md",
        "提示词.md",
        "分镜.md",
    ];
    for wanted in TEXT_PRIORITY {
        if let Some(found) = text_files.iter().find(|n| n.eq_ignore_ascii_case(wanted)) {
            return Some((found.clone(), false));
        }
    }
    if json_files.len() == 1 {
        return Some((json_files[0].clone(), true));
    }
    if text_files.len() == 1 {
        return Some((text_files[0].clone(), false));
    }
    None
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityPreview {
    pub name: String,
    pub kind: String,
    pub action: String,
    pub image_count: usize,
    pub existing_entity_id: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub session_id: String,
    pub preview_version: u64,
    pub name_suffix: Option<String>,
    pub display_root_name: String,
    pub manifest_sha256: String,
    pub format_source: String,
    pub auto_defaults: Option<LegacyDefaults>,
    pub shot_count: usize,
    pub valid_count: usize,
    pub error_count: usize,
    pub warning_count: usize,
    pub max_queue_items: usize,
    pub create_queue_default: bool,
    pub characters: Vec<EntityPreview>,
    pub rows: Vec<Row>,
    pub errors: Vec<crate::application::shot_bulk_service::BulkIssue>,
    pub warnings: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unfinished_imports: Vec<UnfinishedFolderImport>,
}
#[derive(Clone)]
struct Plan {
    manifest: Manifest,
    view: Preview,
    file_sha256: BTreeMap<String, String>,
    entities: Vec<StoryEntity>,
    fingerprints: BTreeMap<String, String>,
    options: PreviewOptions,
}
#[derive(Clone)]
struct Session {
    project_id: String,
    root: PathBuf,
    created_at: chrono::DateTime<chrono::Utc>,
    plan: Plan,
    state: SessionState,
    commit_request: Option<CommitRequest>,
}
pub struct FolderBatchImportService {
    sessions: Mutex<HashMap<String, Session>>,
    journal: Option<Arc<dyn FolderImportJournal>>,
    commit_services: Option<CommitServices>,
    project_bindings:
        Option<Arc<super::project_workflow_binding_service::ProjectWorkflowBindingService>>,
    project_locks: Arc<std::sync::Mutex<BTreeSet<String>>>,
    #[cfg(test)]
    faults: std::sync::Mutex<BTreeSet<&'static str>>,
    definitions: Arc<dyn GenerationDefinitionRepository>,
    admission: Arc<dyn NewGenerationAdmission>,
    shots: Arc<dyn ShotBulkRepository>,
    entities: Arc<StoryEntityService>,
    assets: Arc<dyn AssetRepository>,
    projects: Arc<dyn ProjectRepository>,
    clock: Arc<dyn Clock>,
}
impl FolderBatchImportService {
    pub fn new(
        definitions: Arc<dyn GenerationDefinitionRepository>,
        admission: Arc<dyn NewGenerationAdmission>,
        shots: Arc<dyn ShotBulkRepository>,
        entities: Arc<StoryEntityService>,
        assets: Arc<dyn AssetRepository>,
        projects: Arc<dyn ProjectRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            journal: None,
            commit_services: None,
            project_bindings: None,
            project_locks: Arc::new(std::sync::Mutex::new(BTreeSet::new())),
            #[cfg(test)]
            faults: std::sync::Mutex::new(BTreeSet::new()),
            definitions,
            admission,
            shots,
            entities,
            assets,
            projects,
            clock,
        }
    }
    pub(crate) fn with_journal(mut self, journal: Arc<dyn FolderImportJournal>) -> Self {
        self.journal = Some(journal);
        self
    }

    pub async fn unfinished_imports(
        &self,
        project: &str,
        after_id: Option<&str>,
        manifest: Option<&str>,
    ) -> Result<Vec<UnfinishedFolderImport>, ImportFailure> {
        crate::domain::validate_project_id(project)
            .map_err(|_| failure("INVALID_MANIFEST", "项目标识无效"))?;
        match &self.journal {
            Some(journal) => journal
                .unfinished(project, after_id, manifest)
                .await
                .map_err(|_| journal_error()),
            None => Ok(Vec::new()),
        }
    }

    pub async fn acknowledge_interrupted(
        &self,
        project: &str,
        id: &str,
    ) -> Result<(), ImportFailure> {
        crate::domain::validate_project_id(project)
            .map_err(|_| failure("INVALID_MANIFEST", "项目标识无效"))?;
        let _guard = ProjectImportGuard::acquire(self.project_locks.clone(), project)?;
        if self
            .sessions
            .lock()
            .await
            .get(id)
            .is_some_and(|s| matches!(s.state, SessionState::Writing))
        {
            return Err(failure(
                "IMPORT_IN_PROGRESS",
                "当前会话仍在写入，不能标记为已核对",
            ));
        }
        self.journal
            .as_ref()
            .ok_or_else(journal_error)?
            .acknowledge(project, id)
            .await
            .map_err(|_| journal_error())
    }

    async fn record_stage(
        &self,
        project: &str,
        id: &str,
        stage: &str,
    ) -> Result<(), ImportFailure> {
        if let Some(journal) = &self.journal {
            journal
                .advance(project, id, stage)
                .await
                .map_err(|_| journal_error())?;
        }
        self.injection(stage)
    }

    async fn save_receipt(
        &self,
        project: &str,
        id: &str,
        result: &ImportResult,
    ) -> Result<(), ImportFailure> {
        if let Some(journal) = &self.journal {
            let receipt = serde_json::to_string(result).map_err(|_| journal_error())?;
            journal
                .finish(project, id, &result.outcome, &receipt)
                .await
                .map_err(|_| journal_error())?;
        }
        Ok(())
    }

    pub fn with_project_workflow_bindings(
        mut self,
        bindings: Arc<super::project_workflow_binding_service::ProjectWorkflowBindingService>,
    ) -> Self {
        self.project_bindings = Some(bindings);
        self
    }
    pub async fn pick(&self, project_id: &str, root: PathBuf) -> Result<Preview, ImportFailure> {
        crate::domain::validate_project_id(project_id)
            .map_err(|_| failure("INVALID_MANIFEST", "项目标识无效"))?;
        let id = format!("fbi_{}", uuid::Uuid::new_v4());
        let plan = self
            .build(project_id, &root, &id, 1, &PreviewOptions::default())
            .await?;
        let mut sessions = self.sessions.lock().await;
        sessions.retain(|_, s| {
            matches!(s.state, SessionState::Writing)
                || self
                    .clock
                    .now()
                    .signed_duration_since(s.created_at)
                    .num_minutes()
                    < 30
        });
        if sessions.len() >= 32 {
            return Err(failure(
                "IMPORT_IN_PROGRESS",
                "导入会话过多，请先关闭未使用的预览",
            ));
        }
        let view = plan.view.clone();
        sessions.insert(
            id,
            Session {
                project_id: project_id.into(),
                root,
                created_at: self.clock.now(),
                plan,
                state: SessionState::Previewed,
                commit_request: None,
            },
        );
        Ok(view)
    }
    pub async fn rescan(
        &self,
        id: &str,
        options: PreviewOptions,
    ) -> Result<Preview, ImportFailure> {
        let session = self.session(id).await?;
        if !matches!(session.state, SessionState::Previewed) {
            return Err(failure(
                "SESSION_CONSUMED",
                "写入中的或已结束的会话不能重新校验",
            ));
        }
        if options
            .name_suffix
            .as_ref()
            .is_some_and(|s| s.chars().count() > 80 || s.contains(['\n', '\r', '\0']))
        {
            return Err(failure(
                "INVALID_MANIFEST",
                "名称后缀最长 80 字，不能含换行或 NUL",
            ));
        }
        let version = session
            .plan
            .view
            .preview_version
            .checked_add(1)
            .ok_or_else(|| failure("STALE_PREVIEW", "请重新选择文件夹"))?;
        let plan = self
            .build(&session.project_id, &session.root, id, version, &options)
            .await?;
        let mut sessions = self.sessions.lock().await;
        let live = sessions
            .get_mut(id)
            .ok_or_else(|| failure("SESSION_CONSUMED", "会话已关闭"))?;
        if !matches!(live.state, SessionState::Previewed)
            || live.plan.view.preview_version != session.plan.view.preview_version
        {
            return Err(failure("STALE_PREVIEW", "预览已被更新，请重新校验"));
        }
        live.plan = plan;
        live.created_at = self.clock.now();
        Ok(live.plan.view.clone())
    }
    pub async fn discard(&self, id: &str) -> Result<(), ImportFailure> {
        let mut sessions = self.sessions.lock().await;
        if sessions
            .get(id)
            .is_some_and(|s| matches!(s.state, SessionState::Writing))
        {
            return Err(failure("IMPORT_IN_PROGRESS", "写入中不能丢弃会话"));
        }
        sessions.remove(id);
        Ok(())
    }
    async fn session(&self, id: &str) -> Result<Session, ImportFailure> {
        let sessions = self.sessions.lock().await;
        let s = sessions
            .get(id)
            .ok_or_else(|| failure("SESSION_CONSUMED", "预览已关闭或过期，请重新选择文件夹"))?;
        if !matches!(s.state, SessionState::Writing)
            && self
                .clock
                .now()
                .signed_duration_since(s.created_at)
                .num_minutes()
                >= 30
        {
            return Err(failure("SESSION_CONSUMED", "预览已过期，请重新选择文件夹"));
        }
        Ok(s.clone())
    }
    /// A listed image matching an existing cover satisfies the entity at
    /// that exact position; distinct package pictures remain separate refs.
    async fn dedupe_existing_entity_reference(
        &self,
        root: &Path,
        manifest: &Manifest,
        existing: &[StoryEntity],
        entity: &StoryEntity,
        row: &mut Row,
    ) -> Result<bool, ImportFailure> {
        if !existing.iter().any(|e| e.id == entity.id) {
            return Ok(false);
        }
        let Some(cover) = entity
            .cover_asset_id
            .as_ref()
            .or_else(|| entity.image_asset_ids.first())
        else {
            return Ok(false);
        };
        let id = crate::domain::AssetId::parse(cover)
            .map_err(|_| failure("IMAGE_INVALID", "实体素材标识无效"))?;
        let Some(managed) = self
            .assets
            .find_by_id(&id)
            .await
            .map_err(|_| failure("IMAGE_INVALID", "无法检查实体素材"))?
        else {
            return Ok(false);
        };
        for path in declared_paths(manifest, &entity.name)
            .iter()
            .filter(|path| row.references.contains(path))
        {
            let bytes = read_file(
                root,
                path,
                super::source_asset_import_service::MAX_SOURCE_IMAGE_BYTES,
            )?;
            if sha(&bytes) == managed.sha256 {
                return Ok(true);
            }
        }
        Ok(false)
    }
    async fn auto_folder_manifest(
        &self,
        project_id: &str,
        root: &Path,
        scanned: &[String],
        options: &PreviewOptions,
    ) -> Result<(Manifest, Vec<u8>, Vec<String>), ImportFailure> {
        let mut images = scanned.to_vec();
        images.sort_by(|a, b| natural_cmp(a, b));
        let mut auto_warnings = Vec::new();
        if images.len() > MAX_SHOTS {
            return Err(failure(
                "SCAN_LIMIT_EXCEEDED",
                format!(
                    "共 {} 张图片，单次最多 500 张，请拆分文件夹后导入。",
                    images.len()
                ),
            ));
        }

        // Video generator is strictly controlled by the software (UI selection or
        // project default binding), NEVER chosen or switched by prompt text.
        let (software_selection, generator_note) = self
            .resolve_software_video_generator(
                project_id,
                options.legacy.as_ref().map(|l| l.selection_ref.as_str()),
                !images.is_empty(),
            )
            .await?;
        if let Some(note) = generator_note {
            auto_warnings.push(note);
        }
        let mut generators: BTreeMap<Mode, Generator> = BTreeMap::new();
        let software_mode = if let Some((mode, generator)) = software_selection {
            generators.insert(mode.clone(), generator);
            mode
        } else {
            Mode::Image
        };
        let override_legacy_params = options
            .legacy
            .as_ref()
            .map(|selected| (selected.duration_seconds, selected.width, selected.height));

        let mut fingerprint = Vec::new();
        fingerprint.extend_from_slice(b"folder-auto:v3\n");
        fingerprint.extend_from_slice(
            format!(
                "{software_mode:?}:{:?}:{override_legacy_params:?}\n",
                generators.get(&software_mode)
            )
            .as_bytes(),
        );
        for img in &images {
            fingerprint.extend_from_slice(img.as_bytes());
            fingerprint.push(b'\n');
        }

        // 1) Check per-image sidecar .txt files (same dir or root with same stem)
        let mut sidecar_shots: Vec<Option<AutoEntry>> = vec![None; images.len()];
        let mut sidecar_root_names: BTreeSet<String> = BTreeSet::new();
        let mut sidecar_matched = 0usize;
        for (idx, img) in images.iter().enumerate() {
            let p = Path::new(img);
            let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let same_dir = match p.parent().and_then(|d| d.to_str()) {
                Some(dir) if !dir.is_empty() => format!("{dir}/{stem}.txt"),
                _ => format!("{stem}.txt"),
            };
            let root_txt = format!("{stem}.txt");
            let candidates = if same_dir == root_txt {
                vec![same_dir]
            } else {
                vec![same_dir, root_txt]
            };
            for candidate in candidates {
                if !root
                    .join(&candidate)
                    .try_exists()
                    .map_err(|_| failure("FILE_NOT_FOUND", "无法检查独立提示词"))?
                {
                    continue;
                }
                let bytes = read_file(root, &candidate, 64 * 1024)?;
                let text = std::str::from_utf8(&bytes)
                    .map_err(|_| failure("INVALID_MANIFEST", "独立提示词必须为 UTF-8"))?;
                let parsed = parse_auto_shot_block(text);
                if parsed.1.is_empty() {
                    return Err(failure(
                        "INVALID_MANIFEST",
                        format!("独立提示词为空：{candidate}"),
                    ));
                }
                fingerprint.extend_from_slice(b"sidecar:");
                fingerprint.extend_from_slice(candidate.as_bytes());
                fingerprint.push(b':');
                fingerprint.extend_from_slice(&bytes);
                fingerprint.push(b'\n');
                if !candidate.contains('/')
                    && !sidecar_root_names.insert(candidate.to_ascii_lowercase())
                {
                    return Err(failure(
                        "INVALID_MANIFEST",
                        "多张图片对应同一独立提示词，请将 TXT 放到各自图片旁。",
                    ));
                }
                sidecar_shots[idx] = Some(parsed);
                sidecar_matched += 1;
                break;
            }
        }

        // 2) Check shared smart script file in root (prompts.txt / 分镜.md / prompts.json)
        let mut shared_source_name: Option<String> = None;
        let mut global_meta = AutoShotMeta::default();
        let mut shared_entries = Vec::new();
        if let Some((prompt_file, is_json)) = find_auto_prompt_file(root, &sidecar_root_names) {
            let bytes = read_file(root, &prompt_file, MAX_MANIFEST_BYTES)?;
            let text = std::str::from_utf8(&bytes)
                .map_err(|_| failure("INVALID_MANIFEST", "公共脚本必须为 UTF-8"))?;
            fingerprint.extend_from_slice(b"shared:");
            fingerprint.extend_from_slice(prompt_file.as_bytes());
            fingerprint.push(b':');
            fingerprint.extend_from_slice(&bytes);
            fingerprint.push(b'\n');
            (global_meta, shared_entries) = if is_json {
                parse_auto_json_prompts(text).ok_or_else(|| {
                    failure(
                        "INVALID_MANIFEST",
                        format!("请检查 {prompt_file} 的 JSON 格式和每条提示词，不能包含空项。"),
                    )
                })?
            } else {
                split_smart_script(text, images.len() - sidecar_matched)
            };
            if shared_entries.len() > MAX_SHOTS {
                return Err(failure(
                    "SCAN_LIMIT_EXCEEDED",
                    format!(
                        "脚本含 {} 条提示词，单次最多 500 条，请拆分后导入。",
                        shared_entries.len()
                    ),
                ));
            }
            shared_source_name = Some(prompt_file);
        }

        // 3) Assemble shot specs:
        //    - If shared script exists and either has explicit media hints OR has no sidecars and script drives the shot list,
        //      let script shots drive count (falling back to natural-order unused images for shots without explicit media).
        //    - Otherwise (sidecar .txt or images-only folder), let images drive count.
        struct RawShotSpec {
            name: String,
            prompt: String,
            meta: AutoShotMeta,
            auto_image: Option<String>,
        }
        let mut specs: Vec<RawShotSpec> = Vec::new();
        let script_has_explicit_media = shared_entries
            .iter()
            .any(|(_, _, meta)| has_auto_media(meta));

        if !shared_entries.is_empty()
            && sidecar_matched == 0
            && (script_has_explicit_media || images.is_empty())
        {
            let mut used_imgs = BTreeSet::new();
            for (_, _, meta) in &mut shared_entries {
                resolve_auto_media(meta, &images)?;
                used_imgs.extend(
                    meta.first_frame
                        .iter()
                        .chain(meta.last_frame.iter())
                        .chain(meta.references.iter())
                        .cloned(),
                );
            }
            let available: Vec<_> = images
                .iter()
                .filter(|img| !used_imgs.contains(*img))
                .cloned()
                .collect();
            let implicit: Vec<_> = shared_entries
                .iter()
                .filter(|(_, _, meta)| !has_auto_media(meta))
                .cloned()
                .collect();
            let mut matches = if software_mode != Mode::Text && !images.is_empty() {
                pair_script_positions(
                    &available,
                    &vec![None; available.len()],
                    &implicit,
                    &mut auto_warnings,
                )?
            } else {
                Vec::new()
            }
            .into_iter();
            for (i, (title, prompt, meta)) in shared_entries.into_iter().enumerate() {
                let auto_image = if has_auto_media(&meta) {
                    None
                } else {
                    matches.next().map(|index| available[index].clone())
                };
                let fallback_stem = auto_image
                    .as_deref()
                    .or(meta.first_frame.as_deref())
                    .or_else(|| meta.references.first().map(String::as_str))
                    .and_then(|p| Path::new(p).file_stem().and_then(|s| s.to_str()))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let name = title
                    .or(fallback_stem)
                    .unwrap_or_else(|| format!("镜头 {:02}", i + 1));
                specs.push(RawShotSpec {
                    name,
                    prompt,
                    meta,
                    auto_image,
                });
            }
        } else {
            if script_has_explicit_media {
                return Err(failure(
                    "INVALID_MANIFEST",
                    "公共脚本已指定媒体，同时存在独立 TXT，请统一使用一种绑定方式。",
                ));
            }
            let slots = pair_script(&images, sidecar_shots, shared_entries, &mut auto_warnings)?;
            for (i, (img, slot)) in images.iter().zip(slots).enumerate() {
                let (title, prompt, mut meta) = slot.unwrap_or_default();
                resolve_auto_media(&mut meta, &images)?;
                let stem = Path::new(img)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let name = title
                    .or(stem)
                    .unwrap_or_else(|| format!("镜头 {:02}", i + 1));
                specs.push(RawShotSpec {
                    name,
                    prompt,
                    meta,
                    auto_image: Some(img.clone()),
                });
            }
        }

        if specs.is_empty() {
            return Err(failure(
                "FILE_NOT_FOUND",
                "未识别到有效镜头（请放入分镜图片或 prompts.txt）",
            ));
        }

        // Collect resolution alignment notes
        for note in &global_meta.notes {
            if !auto_warnings.contains(note) {
                auto_warnings.push(note.clone());
            }
        }

        let mut defaults = Parameters::default();
        if let Some((dur, w, h)) = override_legacy_params {
            defaults.duration_seconds = Some(if dur > 0 {
                dur
            } else {
                global_meta.duration_seconds.unwrap_or(5)
            });
            if w > 0 && h > 0 {
                defaults.width = Some(w);
                defaults.height = Some(h);
            } else if let (Some(gw), Some(gh)) = (global_meta.width, global_meta.height) {
                defaults.width = Some(gw);
                defaults.height = Some(gh);
            } else {
                defaults.aspect_ratio = Some(
                    global_meta
                        .aspect_ratio
                        .clone()
                        .unwrap_or_else(|| "16:9".into()),
                );
                defaults.resolution_preset = Some(
                    global_meta
                        .resolution_preset
                        .clone()
                        .unwrap_or_else(|| "0.98".into()),
                );
            }
        } else {
            defaults.duration_seconds = Some(global_meta.duration_seconds.unwrap_or(5));
            if let (Some(w), Some(h)) = (global_meta.width, global_meta.height) {
                defaults.width = Some(w);
                defaults.height = Some(h);
            } else {
                defaults.aspect_ratio = Some(
                    global_meta
                        .aspect_ratio
                        .clone()
                        .unwrap_or_else(|| "16:9".into()),
                );
                defaults.resolution_preset = Some(
                    global_meta
                        .resolution_preset
                        .clone()
                        .unwrap_or_else(|| "0.98".into()),
                );
            }
        }

        let mut matched_prompts = 0usize;
        let mut extracted_meta_rows = 0usize;
        let mut shots: Vec<ManifestShot> = Vec::with_capacity(specs.len());
        for spec in specs {
            for note in &spec.meta.notes {
                if !auto_warnings.contains(note) {
                    auto_warnings.push(note.clone());
                }
            }
            if !spec.prompt.trim().is_empty() {
                matched_prompts += 1;
            }
            if spec.meta.duration_seconds.is_some()
                || spec.meta.aspect_ratio.is_some()
                || spec.meta.resolution_preset.is_some()
                || spec.meta.width.is_some()
            {
                extracted_meta_rows += 1;
            }

            // Adapt media slots strictly to the software-controlled video generator mode.
            let mut first_frame = spec.meta.first_frame.clone();
            let mut last_frame = spec.meta.last_frame.clone();
            let mut references = spec.meta.references.clone();
            let single_img = first_frame
                .clone()
                .or_else(|| references.first().cloned())
                .or(spec.auto_image.clone());
            let shot_mode = match software_mode {
                Mode::Reference => {
                    for extra in first_frame.take().into_iter().chain(last_frame.take()) {
                        if !references.contains(&extra) {
                            references.push(extra);
                        }
                    }
                    if references.is_empty() {
                        if let Some(img) = single_img {
                            references.push(img);
                        }
                    }
                    Mode::Reference
                }
                Mode::Image => {
                    if first_frame.is_none() {
                        first_frame = single_img;
                    }
                    last_frame = None;
                    references.clear();
                    Mode::Image
                }
                Mode::FirstLast => {
                    if first_frame.is_none() {
                        first_frame = single_img;
                    }
                    if last_frame.is_none() {
                        last_frame = references
                            .iter()
                            .find(|r| first_frame.as_deref() != Some(r.as_str()))
                            .cloned();
                    }
                    references.clear();
                    Mode::FirstLast
                }
                Mode::Text => {
                    first_frame = None;
                    last_frame = None;
                    references.clear();
                    Mode::Text
                }
            };

            let (shot_w, shot_h, shot_ar, shot_rp) = if let (Some(w), Some(h)) =
                (spec.meta.width, spec.meta.height)
            {
                (Some(w), Some(h), None, None)
            } else if spec.meta.aspect_ratio.is_some() || spec.meta.resolution_preset.is_some() {
                (
                    None,
                    None,
                    spec.meta.aspect_ratio.clone().or_else(|| {
                        if defaults.width.is_some() {
                            Some("16:9".into())
                        } else {
                            None
                        }
                    }),
                    spec.meta.resolution_preset.clone().or_else(|| {
                        if defaults.width.is_some() {
                            Some("0.98".into())
                        } else {
                            None
                        }
                    }),
                )
            } else {
                (None, None, None, None)
            };

            shots.push(ManifestShot {
                id: None,
                name: Some(spec.name),
                mode: Some(shot_mode),
                generator: None,
                prompt: spec.prompt,
                style: None,
                summary: None,
                soundscape: None,
                music: None,
                first_frame,
                last_frame,
                references,
                reference_videos: vec![],
                reference_audios: vec![],
                characters: vec![],
                opening_composition: None,
                ending_composition: None,
                duration_seconds: spec.meta.duration_seconds,
                aspect_ratio: shot_ar,
                resolution_preset: shot_rp,
                width: shot_w,
                height: shot_h,
                seed: None,
            });
        }

        if let Some(src) = &shared_source_name {
            auto_warnings.insert(
                    0,
                    format!(
                        "已从「{}」识别 {} 个镜头（配对 {} 条提示词，{} 镜含自定义时长/画幅参数），并统一使用软件选定的视频生成器。",
                        src,
                        shots.len(),
                        matched_prompts,
                        extracted_meta_rows
                    ),
                );
        } else if sidecar_matched > 0 {
            auto_warnings.insert(
                    0,
                    format!(
                        "已识别 {} 张分镜图与 {} 个同名 .txt 提示词文件，并统一使用软件选定的视频生成器。",
                        images.len(),
                        sidecar_matched
                    ),
                );
        }
        if matched_prompts < shots.len() {
            auto_warnings.push(format!(
                    "有 {} 个镜头未匹配到提示词：请在文件夹放入 prompts.txt（支持写入时长/画幅/参考图）或与图片同名的 .txt 文件后点「重新校验」。",
                    shots.len() - matched_prompts
                ));
        }

        let folder_title = root
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "分镜文件夹导入".into());
        let manifest = Manifest {
            format: "ai-studio-shot-batch".into(),
            version: 1,
            name: folder_title,
            shot_order: None,
            generators,
            defaults,
            characters: vec![],
            queue: QueueOptions::default(),
            shots,
        };
        let parsed = parse_manifest(
            &serde_json::to_vec(&manifest)
                .map_err(|_| failure("INVALID_MANIFEST", "分镜文件夹自动清单生成失败"))?,
        )?;
        Ok((parsed, fingerprint, auto_warnings))
    }
    async fn build(
        &self,
        project: &str,
        root: &Path,
        id: &str,
        version: u64,
        options: &PreviewOptions,
    ) -> Result<Plan, ImportFailure> {
        let scanned =
            super::source_asset_import_service::scan_import_folder(root).map_err(|_| {
                failure(
                    "LINK_REJECTED",
                    "目录不可安全扫描或超过 4 层/10,000 条目限制",
                )
            })?;
        let has = |name: &str| {
            root.join(name)
                .try_exists()
                .map_err(|_| failure("FILE_NOT_FOUND", "无法检查清单文件"))
        };
        let modern = has("manifest.json")?;
        let (filename, format_source) = if modern {
            (Some("manifest.json"), "manifest")
        } else {
            match (has("h3-batch.json")?, has("h3-omni-batch.json")?) {
                (true, false) => (Some("h3-batch.json"), "h3-batch"),
                (false, true) => (Some("h3-omni-batch.json"), "h3-omni-batch"),
                (true, true) => {
                    return Err(failure(
                        "INVALID_MANIFEST",
                        "同时存在两种旧清单，请保留一种或提供 manifest.json",
                    ))
                }
                _ if !scanned.is_empty()
                    || find_auto_prompt_file(root, &BTreeSet::new()).is_some() =>
                {
                    (None, "folder-auto")
                }
                _ => {
                    return Err(failure(
                        "FILE_NOT_FOUND",
                        "文件夹缺少 manifest.json，且未发现可用的分镜图片或 prompts.txt",
                    ))
                }
            }
        };
        let mut auto_warnings: Vec<String> = Vec::new();
        let (bytes, mut manifest) = if let Some(file_name) = filename {
            let bytes = read_file(root, file_name, MAX_MANIFEST_BYTES)?;
            let manifest = if modern {
                if options.legacy.is_some() {
                    return Err(failure(
                        "INVALID_MANIFEST",
                        "现代 manifest 的生成器与参数不可由旧版选项覆盖",
                    ));
                }
                parse_manifest(&bytes)?
            } else {
                legacy_manifest(&bytes, format_source, options)?
            };
            (bytes, manifest)
        } else {
            let (manifest, fingerprint, warnings) = self
                .auto_folder_manifest(project, root, &scanned, options)
                .await?;
            auto_warnings = warnings;
            (fingerprint, manifest)
        };
        // Apply after media/sidecar pairing so each shot keeps its references and prompt.
        // Preview, saved project ordinals and queue items all consume this same order.
        if manifest.shot_order != Some(ManifestShotOrder::Manifest)
            && order_numbered_shots(&mut manifest.shots)
        {
            auto_warnings
                .push("已按镜头编号从小到大排序；预览、生成和成片导出将沿用此顺序。".into());
        }
        if self
            .projects
            .find_by_id(project)
            .await
            .map_err(|_| failure("PROJECT_UNAVAILABLE", "无法读取项目"))?
            .is_none()
        {
            return Err(failure("PROJECT_UNAVAILABLE", "项目不存在"));
        }
        // A package written for an older version of a built-in workflow
        // follows that workflow's current version (same rule as the
        // registration-time selection migration); anything else is
        // validated exactly as written below.
        let mut generator_warnings: Vec<String> = Vec::new();
        for generator in manifest.generators.values_mut() {
            if let Some(current) = self
                .definitions
                .resolve_superseded_pair(&generator.workflow_version_id, &generator.recipe_id)
                .await
                .map_err(|_| failure("GENERATOR_UNAVAILABLE", "无法读取生成器"))?
            {
                generator.workflow_version_id = current.workflow_version_id;
                generator.recipe_id = current.recipe_id;
                let warning = format!(
                    "导入包指定的工作流「{}」版本已更新，已改用最新版本 {}",
                    current.workflow_name, current.current_version
                );
                if !generator_warnings.contains(&warning) {
                    generator_warnings.push(warning);
                }
            }
        }
        let names = self
            .shots
            .list_bulk_data(project)
            .await
            .map_err(|_| failure("PROJECT_UNAVAILABLE", "无法读取当前项目镜头"))?
            .into_iter()
            .map(|s| s.shot.name)
            .collect::<Vec<_>>();
        let existing = self
            .entities
            .list(project, None)
            .await
            .map_err(|_| failure("PROJECT_UNAVAILABLE", "无法读取当前项目实体"))?;
        let mut entities = existing.clone();
        for (i, entity) in manifest.characters.iter().enumerate() {
            let declared_kind = entity.kind.as_deref().unwrap_or("character");
            if existing
                .iter()
                .any(|e| e.name == entity.name && e.kind.as_str() != declared_kind)
            {
                return Err(failure(
                    "INVALID_MANIFEST",
                    format!("实体 {} 与项目中已有的同名实体类型不同", entity.name),
                ));
            }
            if let Some(conflict) = existing.iter().find(|e| {
                e.kind.as_str() == declared_kind
                    && e.name != entity.name
                    && e.name.to_lowercase() == entity.name.to_lowercase()
            }) {
                return Err(failure(
                        "INVALID_MANIFEST",
                        format!(
                            "实体 {} 与项目中已有同类型实体「{}」仅大小写不同；同类型名称不区分大小写，请统一大小写复用或修改名称",
                            entity.name, conflict.name
                        ),
                    ));
            }
            if !existing.iter().any(|e| {
                e.name == entity.name
                    && e.kind.as_str() == entity.kind.as_deref().unwrap_or("character")
            }) {
                entities.push(StoryEntity {
                    id: format!("manifest-{i}"),
                    project_id: project.into(),
                    name: entity.name.clone(),
                    kind: crate::domain::story_entity::StoryEntityKind::parse(
                        entity.kind.as_deref().unwrap_or("character"),
                    )
                    .map_err(|_| failure("INVALID_MANIFEST", "实体类型无效"))?,
                    description: entity.description.clone().unwrap_or_default(),
                    cover_asset_id: None,
                    image_asset_ids: vec![],
                    created_at: String::new(),
                    updated_at: String::new(),
                });
            }
        }
        let mut rows = normalize(&manifest, options.name_suffix.as_deref(), &names);
        let mut file_sha256 = BTreeMap::new();
        let mut fingerprints = BTreeMap::new();
        let mut used = BTreeSet::new();
        for row in &mut rows {
            if crate::domain::canonical_shot_name(&row.name).is_err() {
                row_error(
                    row,
                    failure("INVALID_MANIFEST", "镜头名称不符合正式命名规则"),
                );
            }
            let mentions = if row.mode == Mode::Reference {
                super::shot_video_input_service::explicit_ref2va_entity_mentions(
                    &row.prompt,
                    &row.prompt_sections,
                    project,
                    &entities,
                )
            } else {
                super::shot_video_input_service::explicit_entity_mentions(
                    &row.prompt,
                    project,
                    &entities,
                )
            };
            let mentioned_names: Vec<_> = mentions
                .as_ref()
                .map(|items| items.iter().map(|entity| entity.name.clone()).collect())
                .unwrap_or_default();
            let mut reference_paths = row.references.clone();
            let listed_before = row.references.clone();
            match mentions {
                Err(error) => {
                    row_error(row, failure("ENTITY_REFERENCE_UNKNOWN", error.to_string()))
                }
                Ok(mentions) => {
                    for entity in &mentions {
                        if !row.entity_names.contains(&entity.name) {
                            row.entity_names.push(entity.name.clone());
                        }
                    }
                    for entity in mentions {
                        // One image per entity per shot: a reused entity whose
                        // declared package image is also listed in `references`
                        // is the same reference, not a second one.
                        // The package image replaces the cover at commit and is
                        // already counted once through `row.references`.
                        if self
                            .dedupe_existing_entity_reference(
                                root, &manifest, &existing, entity, row,
                            )
                            .await?
                        {
                            continue;
                        }
                        match entity_image(&manifest, &existing, entity) {
                            Ok(path) => {
                                if !reference_paths.contains(&path) {
                                    reference_paths.push(path);
                                }
                            }
                            Err(error) => row_error(row, error),
                        }
                    }
                }
            }
            // Paths dropped as duplicates of a project image are not counted.
            reference_paths.retain(|p| !listed_before.contains(p) || row.references.contains(p));
            for (label, name) in [
                ("开场构图", row.opening_composition.clone()),
                ("结尾构图", row.ending_composition.clone()),
            ] {
                let Some(name) = name else { continue };
                let key = name.trim().to_lowercase();
                let named: Vec<_> = entities
                    .iter()
                    .filter(|e| e.name.trim().to_lowercase() == key)
                    .collect();
                let composition = named
                    .iter()
                    .find(|e| e.kind == crate::domain::story_entity::StoryEntityKind::Composition);
                match composition {
                        None if named.is_empty() => row_error(
                            row,
                            failure(
                                "COMPOSITION_USAGE_UNKNOWN",
                                format!("{label}「{name}」不存在，请在 characters 中声明 kind 为 composition 的实体，或使用项目中已有的构图"),
                            ),
                        ),
                        None => row_error(
                            row,
                            failure(
                                "COMPOSITION_USAGE_WRONG_KIND",
                                format!("{label}「{name}」不是构图类型，只能选择构图"),
                            ),
                        ),
                        Some(entity) => {
                            if !mentioned_names.contains(&entity.name) {
                                row_error(
                                    row,
                                    failure(
                                        "COMPOSITION_USAGE_UNBOUND",
                                        format!("{label}「{name}」需要在提示词中以 @{} 引用", entity.name),
                                    ),
                                );
                            } else if entity.name != name {
                                // Store the canonical entity name for commit lookup.
                                if label == "开场构图" {
                                    row.opening_composition = Some(entity.name.clone());
                                } else {
                                    row.ending_composition = Some(entity.name.clone());
                                }
                            }
                        }
                    }
            }
            let mut files: BTreeSet<String> = row
                .first_frame
                .iter()
                .chain(row.last_frame.iter())
                .chain(row.references.iter())
                .cloned()
                .collect();
            for name in row.entity_names.clone() {
                let matches: Vec<_> = entities.iter().filter(|e| e.name == name).collect();
                if matches.len() != 1 {
                    row_error(
                        row,
                        failure(
                            "ENTITY_REFERENCE_AMBIGUOUS",
                            "实体不存在或同名，请使用唯一实体名称",
                        ),
                    );
                    continue;
                }
                let entity = matches[0];
                used.insert(entity.id.clone());
                if !existing.iter().any(|e| e.id == entity.id) {
                    if let Some(declared) = manifest.characters.iter().find(|e| e.name == name) {
                        files.extend(declared.images.iter().cloned());
                    }
                } else {
                    let cover = entity
                        .cover_asset_id
                        .as_ref()
                        .or_else(|| entity.image_asset_ids.first());
                    if let Some(asset) = cover {
                        match crate::domain::AssetId::parse(asset) {
                            Err(_) => row_error(
                                row,
                                failure("ENTITY_REFERENCE_MISSING_IMAGE", "实体参考素材不可用"),
                            ),
                            Ok(asset) => {
                                let available =
                                    self.assets.find_by_id(&asset).await.map_err(|_| {
                                        failure("IMAGE_INVALID", "无法检查实体素材")
                                    })?;
                                let receipt = self
                                    .assets
                                    .find_external_import(project, &asset)
                                    .await
                                    .map_err(|_| failure("IMAGE_INVALID", "无法检查素材收据"))?;
                                let file_present = if let Some(asset) = &available {
                                    self.projects.get_storage_root(project).await.map_err(|_| failure("IMAGE_INVALID", "无法检查项目存储"))?
                                            .is_some_and(|root| matches!(crate::application::ports::inspect_asset_read_path(&root, Path::new(&asset.storage_path)), crate::application::ports::AssetReadInspection::Present { .. }))
                                } else {
                                    false
                                };
                                if !file_present
                                    || available.as_ref().is_none_or(|a| {
                                        a.project_id != project
                                            || a.source_task_id.is_some()
                                            || a.category != crate::domain::SOURCE_IMAGE_CATEGORY
                                    })
                                    || receipt.is_none()
                                {
                                    row_error(
                                        row,
                                        failure(
                                            "IMAGE_INVALID",
                                            "实体图片必须是当前项目具有导入收据的外部 SOURCE 图片",
                                        ),
                                    );
                                }
                            }
                        }
                    } else {
                        row_error(
                            row,
                            failure("ENTITY_REFERENCE_MISSING_IMAGE", "实体没有关联图片"),
                        );
                    }
                }
            }
            for file in files {
                if scanned.contains(&file) && file_sha256.contains_key(&file) {
                    continue;
                }
                match read_file(
                    root,
                    &file,
                    super::source_asset_import_service::MAX_SOURCE_IMAGE_BYTES,
                ) {
                    Ok(bytes) => {
                        let name = Path::new(&file)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("");
                        if !scanned.contains(&file)
                            || source_asset_import_service::inspect_import_image(name, &bytes)
                                .is_err()
                        {
                            row_error(
                                row,
                                failure(
                                    "IMAGE_INVALID",
                                    "参考文件必须是扩展名匹配、可解码的 PNG/JPEG/WebP 图片",
                                ),
                            );
                        } else {
                            file_sha256.insert(file, sha(&bytes));
                        }
                    }
                    Err(error) => row_error(row, error),
                }
            }
            for (media_files, kind) in [
                (row.reference_audios.clone(), SourceMediaKind::Audio),
                (row.reference_videos.clone(), SourceMediaKind::Video),
            ] {
                for file in media_files {
                    if media_kind_for_path(&file) != Some(kind) {
                        row_error(row, invalid_reference_media(kind));
                        continue;
                    }
                    if file_sha256.contains_key(&file) {
                        continue;
                    }
                    let media_root = root.to_owned();
                    let media_file = file.clone();
                    match import_disk_work(move || {
                        fingerprint_reference_media(&media_root, &media_file, kind)
                    })
                    .await
                    {
                        Ok(digest) => {
                            let Some(services) = &self.commit_services else {
                                row_error(
                                    row,
                                    failure("MEDIA_PROBE_UNAVAILABLE", "素材检查服务不可用"),
                                );
                                continue;
                            };
                            if services
                                .source
                                .check_folder_media_metadata(root, &file, kind)
                                .await
                                .is_ok()
                            {
                                file_sha256.insert(file, digest);
                            } else {
                                row_error(row, failure(
                                        match kind {
                                            SourceMediaKind::Audio => "AUDIO_INVALID",
                                            SourceMediaKind::Video => "VIDEO_INVALID",
                                        },
                                        "无法读取参考媒体的时长或视频尺寸，请检查文件并确认 ffprobe 可用",
                                    ));
                            }
                        }
                        Err(error) => row_error(row, error),
                    }
                }
            }
            row.reference_count = reference_paths.iter().collect::<BTreeSet<_>>().len();
            if row.mode == Mode::Reference {
                match ordered_reference_preview(
                    row,
                    &reference_paths,
                    &entities,
                    &manifest,
                    &existing,
                ) {
                    Ok(paths) => row.reference_preview = paths,
                    Err(error) => row_error(row, error),
                }
            }
            if let Some(generator) = &row.generator {
                let generator = generator.clone();
                let pair = serde_json::to_string(&generator).expect("serializable generator");
                let definition = self
                    .definitions
                    .find_active(&generator.workflow_version_id, &generator.recipe_id)
                    .await
                    .map_err(|_| failure("GENERATOR_UNAVAILABLE", "无法读取生成器"))?;
                let admitted = self
                    .admission
                    .is_available_for_new_generation(
                        &generator.workflow_version_id,
                        &generator.recipe_id,
                    )
                    .await
                    .map_err(|_| failure("GENERATOR_UNAVAILABLE", "无法检查生成器准入"))?;
                match definition.filter(|_| admitted) {
                    None => row_error(
                        row,
                        failure("GENERATOR_UNAVAILABLE", "所选生成器不允许新的视频生产"),
                    ),
                    Some(definition) => {
                        fingerprints.insert(
                            pair,
                            format!(
                                "{}:{}",
                                definition.workflow_sha256, definition.recipe_sha256
                            ),
                        );
                        if row.width > 0 && row.height > 0 {
                            if let Err(error) =
                                validate_definition(row, &definition, &reference_paths)
                            {
                                row_error(row, error);
                            }
                        }
                    }
                }
            }
        }
        let characters = entities
            .iter()
            .filter(|e| used.contains(&e.id))
            .map(|e| EntityPreview {
                name: e.name.clone(),
                kind: e.kind.as_str().into(),
                action: if existing.iter().any(|old| old.id == e.id) {
                    "reuse"
                } else {
                    "create"
                }
                .into(),
                image_count: if existing.iter().any(|old| old.id == e.id) {
                    e.image_asset_ids.len()
                } else {
                    manifest
                        .characters
                        .iter()
                        .find(|m| m.name == e.name)
                        .map(|m| m.images.len())
                        .unwrap_or(0)
                },
                existing_entity_id: existing
                    .iter()
                    .find(|old| old.id == e.id)
                    .map(|old| old.id.clone()),
            })
            .collect();
        let mut warnings = if scanned.iter().any(|p| !file_sha256.contains_key(p)) {
            vec!["目录含未引用图片；只会导入选中有效行实际使用的文件。".into()]
        } else {
            vec![]
        };
        warnings.extend(generator_warnings);
        // Non-blocking: a composition picture from the package that looks
        // like a rendered scene may fight the scene picture's background.
        for entity in entities
            .iter()
            .filter(|e| e.kind == crate::domain::story_entity::StoryEntityKind::Composition)
        {
            let Some(path) = declared_paths(&manifest, &entity.name).into_iter().next() else {
                continue;
            };
            if read_file(
                root,
                &path,
                super::source_asset_import_service::MAX_SOURCE_IMAGE_BYTES,
            )
            .is_ok_and(|bytes| super::shot_video_input_service::composition_looks_detailed(&bytes))
            {
                warnings.push(super::shot_video_input_service::composition_detail_hint(
                    &entity.name,
                ));
            }
        }
        for declared in &manifest.characters {
            if let Some(old) = existing.iter().find(|e| e.name == declared.name) {
                warnings.push(format!(
                        "复用实体 {}：保留既有封面、图片和描述；清单显式参考图按原顺序保留，同字节封面在原位置复用已有素材。",
                        declared.name
                    ));
                let given = declared.description.as_deref().unwrap_or("").trim();
                if fill_description(&old.description, declared.description.as_deref()).is_some() {
                    warnings.push(format!(
                            "「{}」已有描述为空或不是英文，但导入不会改写既有实体；如需更新请在素材库明确编辑。",
                            declared.name
                        ));
                } else if !given.is_empty() && given != old.description.trim() {
                    warnings.push(format!(
                        "「{}」已有英文描述，保留原描述，未使用清单中的描述。",
                        declared.name
                    ));
                }
            } else if existing
                .iter()
                .any(|e| e.name.to_lowercase() == declared.name.to_lowercase())
            {
                warnings.push(format!(
                    "实体 {} 与已有名称仅大小写不同；@ 引用仍精确区分大小写。",
                    declared.name
                ));
            }
        }
        if !modern && format_source != "folder-auto" {
            warnings.push("使用旧版 H3 清单，建议迁移到 manifest.json。".into());
        }
        warnings.extend(auto_warnings);
        if manifest.queue.auto_start == Some(true) {
            warnings.push("清单申请了自动开始，但仍需在确认区域明确勾选；默认不执行生产。".into());
        }
        let auto_defaults = if format_source == "folder-auto" {
            let selection_ref = manifest
                .generators
                .values()
                .next()
                .map(|pair| {
                    super::product::selection_ref::ExactGeneratorSelection {
                        workflow_version_id: pair.workflow_version_id.clone(),
                        recipe_id: pair.recipe_id.clone(),
                    }
                    .encode()
                })
                .transpose()
                .map_err(|_| failure("GENERATOR_UNAVAILABLE", "无法读取生成器标识"))?
                .unwrap_or_default();
            let (width, height) =
                resolution(&manifest.defaults, &ManifestShot::default()).unwrap_or_default();
            Some(LegacyDefaults {
                selection_ref,
                duration_seconds: manifest.defaults.duration_seconds.unwrap_or(5),
                width,
                height,
            })
        } else {
            None
        };
        let manifest_sha256 = sha(&bytes);
        let view = Preview {
            session_id: id.into(),
            preview_version: version,
            name_suffix: options.name_suffix.clone(),
            display_root_name: root
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "所选目录".into()),
            manifest_sha256: manifest_sha256.clone(),
            format_source: format_source.into(),
            auto_defaults,
            shot_count: rows.len(),
            valid_count: rows.iter().filter(|r| r.errors.is_empty()).count(),
            error_count: rows.iter().filter(|r| !r.errors.is_empty()).count(),
            warning_count: warnings.len(),
            max_queue_items: super::shot_batch_service::MAX_SHOT_BATCH_ITEMS,
            create_queue_default: manifest.queue.create.unwrap_or(true),
            characters,
            rows,
            errors: vec![],
            warnings,
            unfinished_imports: self
                .unfinished_imports(project, None, Some(&manifest_sha256))
                .await?,
        };
        Ok(Plan {
            manifest,
            view,
            file_sha256,
            entities,
            fingerprints,
            options: options.clone(),
        })
    }
}
fn row_error(row: &mut Row, error: ImportFailure) {
    row.errors
        .push(crate::application::shot_bulk_service::BulkIssue {
            code: error.code,
            message: error.message,
            row_number: Some(row.row_number),
            shot_id: None,
        });
}
fn checked_import_file(
    root: &Path,
    relative: &str,
    limit: u64,
) -> Result<(std::fs::File, u64), ImportFailure> {
    if !safe_relative_path(relative) {
        return Err(failure("PATH_OUTSIDE_ROOT", "拒绝不安全相对路径"));
    }
    let file = source_asset_import_service::open_import_file(root, relative)
        .map_err(|_| failure("FILE_NOT_FOUND", "文件不可安全读取、丢失或已被替换"))?;
    let size = file
        .metadata()
        .map_err(|_| failure("IMAGE_INVALID", "无法检查文件"))?
        .len();
    if size > limit {
        return Err(failure("SCAN_LIMIT_EXCEEDED", "文件超过安全大小限制"));
    }
    Ok((file, size))
}

fn read_file(root: &Path, relative: &str, limit: u64) -> Result<Vec<u8>, ImportFailure> {
    let (file, size) = checked_import_file(root, relative, limit)?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| failure("IMAGE_INVALID", "文件读取失败"))?;
    if bytes.len() as u64 != size {
        return Err(failure("STALE_PREVIEW", "文件在读取期间发生变化"));
    }
    Ok(bytes)
}

fn invalid_reference_media(kind: SourceMediaKind) -> ImportFailure {
    match kind {
        SourceMediaKind::Audio => failure(
            "AUDIO_INVALID",
            "参考音频必须是有效的 WAV/MP3/FLAC/OGG/M4A/AAC 文件",
        ),
        SourceMediaKind::Video => failure(
            "VIDEO_INVALID",
            "参考视频必须是有效的 MP4/MOV/WEBM/MKV 文件",
        ),
    }
}

async fn import_disk_work<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ImportFailure> + Send + 'static,
) -> Result<T, ImportFailure> {
    static VALIDATION: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let permit = VALIDATION
        .acquire()
        .await
        .map_err(|_| failure("STALE_PREVIEW", "文件核验暂不可用，请重试"))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    })
    .await
    .map_err(|_| failure("STALE_PREVIEW", "文件核验未完成，请重试"))?
}

fn fingerprint_reference_media(
    root: &Path,
    relative: &str,
    kind: SourceMediaKind,
) -> Result<String, ImportFailure> {
    let (mut file, size) = checked_import_file(root, relative, kind.max_bytes())?;
    let mut prefix = [0; source_asset_import_service::SOURCE_SIGNATURE_BYTES];
    let len = size.min(prefix.len() as u64) as usize;
    let prefix = &mut prefix[..len];
    file.read_exact(prefix)
        .map_err(|_| invalid_reference_media(kind))?;
    let extension = file_extension(relative).ok_or_else(|| invalid_reference_media(kind))?;
    source_asset_import_service::validate_source_signature(kind, &extension, prefix)
        .map_err(|_| invalid_reference_media(kind))?;
    let mut hasher = Sha256::new();
    hasher.update(prefix);
    let remaining = std::io::copy(
        &mut file.take(kind.max_bytes() + 1 - len as u64),
        &mut hasher,
    )
    .map_err(|_| invalid_reference_media(kind))?;
    if remaining + len as u64 != size {
        return Err(failure("STALE_PREVIEW", "文件在读取期间发生变化"));
    }
    Ok(format!("{:x}", hasher.finalize()))
}
/// English manifest appearance text for a reused entity whose description
/// is empty or not English. English text is never overwritten.
fn fill_description(current: &str, given: Option<&str>) -> Option<String> {
    use super::shot_video_input_service::mostly_english;
    let given = given?.trim();
    let current = current.trim();
    (!given.is_empty()
        && mostly_english(given)
        && given != current
        && (current.is_empty() || !mostly_english(current)))
    .then(|| given.to_string())
}
/// Cover first, then other declared images of a manifest entity.
fn declared_paths(manifest: &Manifest, name: &str) -> Vec<String> {
    manifest
        .characters
        .iter()
        .find(|e| e.name == name)
        .map(|e| {
            let mut paths: Vec<String> = e.cover.iter().cloned().collect();
            for image in &e.images {
                if !paths.contains(image) {
                    paths.push(image.clone());
                }
            }
            paths
        })
        .unwrap_or_default()
}
fn ordered_reference_preview(
    row: &Row,
    paths: &[String],
    entities: &[StoryEntity],
    manifest: &Manifest,
    existing: &[StoryEntity],
) -> Result<Vec<String>, ImportFailure> {
    let original: Vec<_> = paths
        .iter()
        .map(|path| {
            crate::domain::AssetId::parse(format!("ast_{}", sha(path.as_bytes())))
                .expect("hash asset identity")
        })
        .collect();
    let mut references = original.clone();
    let projected = entities
        .iter()
        .cloned()
        .map(|mut entity| {
            entity.cover_asset_id = entity_image(manifest, existing, &entity)
                .ok()
                .and_then(|path| paths.iter().position(|p| *p == path))
                .map(|index| original[index].to_string());
            entity.image_asset_ids.clear();
            entity
        })
        .collect::<Vec<_>>();
    let usage = crate::domain::story_entity::ShotCompositionUsage {
        opening_entity_id: row
            .opening_composition
            .as_ref()
            .and_then(|name| projected.iter().find(|entity| entity.name == *name))
            .map(|entity| entity.id.clone()),
        ending_entity_id: row
            .ending_composition
            .as_ref()
            .and_then(|name| projected.iter().find(|entity| entity.name == *name))
            .map(|entity| entity.id.clone()),
    };
    let reordered = super::shot_video_input_service::order_composition_references(
        &mut references,
        &projected,
        &usage,
    );
    if reordered
        && super::shot_video_input_service::ref2va_prompt_texts(&row.prompt, &row.prompt_sections)
            .any(|text| text.contains("<Picture "))
    {
        return Err(failure(
            "PICTURE_ORDER_AMBIGUOUS",
            "首尾构图会重排参考图，请将手写 Picture 编号改为 @实体后重新校验",
        ));
    }
    Ok(references
        .iter()
        .map(|id| {
            paths[original
                .iter()
                .position(|original| original == id)
                .expect("ordered reference identity")]
            .clone()
        })
        .collect())
}
fn entity_image(
    manifest: &Manifest,
    existing: &[StoryEntity],
    entity: &StoryEntity,
) -> Result<String, ImportFailure> {
    if existing.iter().any(|e| e.id == entity.id) {
        entity
            .cover_asset_id
            .as_ref()
            .or_else(|| entity.image_asset_ids.first())
            .map(|id| format!("managed:{id}"))
            .ok_or_else(|| failure("ENTITY_REFERENCE_MISSING_IMAGE", "实体缺少参考图片"))
    } else {
        manifest
            .characters
            .iter()
            .find(|e| e.name == entity.name)
            .and_then(|e| e.cover.as_ref().or_else(|| e.images.first()))
            .cloned()
            .ok_or_else(|| failure("ENTITY_REFERENCE_MISSING_IMAGE", "新实体缺少参考图片"))
    }
}
fn validate_definition(
    row: &Row,
    definition: &crate::application::ports::GenerationDefinition,
    references: &[String],
) -> Result<(), ImportFailure> {
    use super::shot_workflow_compatibility::{classify_shot_recipe, ShotVideoInputMode};
    use crate::domain::{CompileRequest, InputValue, SeedValue, ShotStage, WorkflowDocument};
    let recipe = crate::compiler::RecipeParser::parse(&definition.recipe_yaml)
        .map_err(|_| failure("GENERATOR_UNAVAILABLE", "Recipe 无效"))?;
    let compatibility = classify_shot_recipe(ShotStage::Video, &definition.workflow_id, &recipe)
        .map_err(|_| failure("MODE_MISMATCH", "Recipe 不支持镜头视频输入"))?;
    let single_image_key = match (&row.mode, &compatibility.input_mode) {
        (Mode::Image, ShotVideoInputMode::SingleImage { key })
            if matches!(key.as_str(), "first_frame" | "image" | "reference_image") =>
        {
            Some(key.as_str())
        }
        _ => None,
    };
    let compatible = match (&row.mode, &compatibility.input_mode) {
        (Mode::FirstLast, ShotVideoInputMode::FirstLast)
        | (Mode::Reference, ShotVideoInputMode::ReferenceMedia) => true,
        (Mode::Reference, ShotVideoInputMode::ReferenceImages { key, .. }) => {
            key == "reference_images"
        }
        (Mode::Image, ShotVideoInputMode::SingleImage { .. }) => single_image_key.is_some(),
        (Mode::Text, ShotVideoInputMode::TextOnly) => true,
        _ => false,
    };
    if !compatible {
        return Err(failure(
            "MODE_MISMATCH",
            "所选 Recipe 的正式输入模式与该行不一致",
        ));
    }
    let mut values = BTreeMap::from([("prompt".into(), InputValue::String(row.prompt.clone()))]);
    if recipe.inputs.contains_key("width") {
        values.insert("width".into(), InputValue::Integer(row.width));
    }
    if recipe.inputs.contains_key("height") {
        values.insert("height".into(), InputValue::Integer(row.height));
    }
    if recipe.inputs.contains_key("duration_seconds") {
        values.insert(
            "duration_seconds".into(),
            InputValue::Integer(row.duration_seconds),
        );
    }
    if let Some(seed) = row.seed {
        if recipe.inputs.contains_key("seed") {
            values.insert("seed".into(), InputValue::Seed(SeedValue::Fixed(seed)));
        }
    }
    if let Some(path) = &row.first_frame {
        values.insert(
            single_image_key.unwrap_or("first_frame").into(),
            InputValue::Image(path.clone()),
        );
    }
    if let Some(path) = &row.last_frame {
        values.insert("last_frame".into(), InputValue::Image(path.clone()));
    }
    if row.mode == Mode::Reference {
        values.insert(
            "reference_images".into(),
            InputValue::Images(references.to_vec()),
        );
        if recipe.inputs.contains_key("reference_videos") {
            values.insert(
                "reference_videos".into(),
                InputValue::Videos(row.reference_videos.clone()),
            );
        } else if !row.reference_videos.is_empty() {
            return Err(failure("MODE_MISMATCH", "所选 Recipe 不支持参考视频"));
        }
        if recipe.inputs.contains_key("reference_audios") {
            values.insert(
                "reference_audios".into(),
                InputValue::Audios(row.reference_audios.clone()),
            );
        } else if !row.reference_audios.is_empty() {
            return Err(failure("MODE_MISMATCH", "所选 Recipe 不支持参考音频"));
        }
    }
    let workflow = WorkflowDocument::parse(definition.workflow_json.clone())
        .map_err(|_| failure("GENERATOR_UNAVAILABLE", "工作流无效"))?;
    super::product::h3_resolution::compile_checked(
        &crate::compiler::WorkflowCompiler,
        &workflow,
        &recipe,
        &CompileRequest::new(values),
    )
    .map_err(|e| {
        if let crate::compiler::CompileError::InputOutOfRange { input, value, .. } = &e {
            if input == "duration_seconds"
                && *value > super::product::h3_resolution::MAX_SHOT_DURATION_SECONDS
            {
                return failure(
                    "DURATION_TOO_LONG",
                    super::product::h3_resolution::SHOT_DURATION_LIMIT_MESSAGE,
                );
            }
        }
        let code = match &e {
            crate::compiler::CompileError::InputOutOfRange { input, .. }
                if input == "duration_seconds" =>
            {
                "DURATION_OUT_OF_RANGE"
            }
            crate::compiler::CompileError::InputOutOfRange { input, .. }
                if input == "width" || input == "height" =>
            {
                "RESOLUTION_UNSUPPORTED"
            }
            _ => "INPUT_VALIDATION_FAILED",
        };
        failure(code, e.to_string())
    })?;
    Ok(())
}

#[derive(Clone)]
enum SessionState {
    Previewed,
    Writing,
    Terminal(Box<ImportResult>),
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommitRequest {
    pub session_id: String,
    pub preview_version: u64,
    pub manifest_sha256: String,
    pub include_row_keys: Vec<String>,
    pub create_queue: bool,
    pub auto_start: bool,
    pub name_suffix: Option<String>,
}
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Residual {
    pub unverified_file_cleanup: bool,
    pub shot_ids: Vec<String>,
    pub entity_ids: Vec<String>,
    pub asset_ids: Vec<String>,
    pub batch_id: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompensationError {
    pub target: String,
    pub id: String,
    pub message: String,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedRowReceipt {
    pub row_key: String,
    pub shot_id: String,
    pub name: String,
}
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub outcome: String,
    pub failure: Option<ImportFailure>,
    pub compensation_errors: Vec<CompensationError>,
    pub created_shot_ids: Vec<String>,
    pub created_rows: Vec<ImportedRowReceipt>,
    pub reused_entity_ids: Vec<String>,
    pub created_entity_ids: Vec<String>,
    pub imported_asset_ids: Vec<String>,
    pub batch_id: Option<String>,
    pub item_count: usize,
    pub auto_started: bool,
    pub auto_queued: bool,
    pub residual: Residual,
    pub warnings: Vec<String>,
}
use super::production_start_admission_service::ProductionStartDisposition;

/// Test seam for explicit Start only; the product adapter delegates to the existing admission/Queue authority.
#[async_trait::async_trait]
pub trait ImportStart: Send + Sync {
    async fn start(
        &self,
        project: &str,
        batch: &str,
    ) -> Result<ProductionStartDisposition, ImportFailure>;
}
#[async_trait::async_trait]
impl ImportStart for super::production_start_admission_service::ProductionStartAdmissionService {
    async fn start(
        &self,
        project: &str,
        batch: &str,
    ) -> Result<ProductionStartDisposition, ImportFailure> {
        self.request_start(project, batch).await.map_err(|_| {
            failure(
                "QUEUE_START_FAILED",
                "正式启动失败；批次已保留，请到生产队列检查后显式启动",
            )
        })
    }
}
pub struct CommitServices {
    pub bulk: Arc<super::shot_bulk_service::ShotBulkService>,
    pub shots: Arc<super::shot_service::ShotService>,
    pub source: Arc<super::source_asset_import_service::SourceAssetImportService>,
    pub inputs: Arc<super::shot_video_input_service::ShotVideoInputService>,
    pub batch: Arc<super::shot_batch_service::ShotBatchService>,
    pub queue: Arc<super::production_queue_service::ProductionQueueService>,
    pub deletion: Arc<super::asset_deletion_service::AssetDeletionService>,
    pub start: Arc<dyn ImportStart>,
}
struct ProjectImportGuard {
    project: String,
    locks: Arc<std::sync::Mutex<BTreeSet<String>>>,
}
impl ProjectImportGuard {
    fn acquire(
        locks: Arc<std::sync::Mutex<BTreeSet<String>>>,
        project: &str,
    ) -> Result<Self, ImportFailure> {
        if !locks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(project.into())
        {
            return Err(failure(
                "IMPORT_IN_PROGRESS",
                "当前项目正在提交另一份导入，请稍后查看结果",
            ));
        }
        Ok(Self {
            project: project.into(),
            locks,
        })
    }
}
impl Drop for ProjectImportGuard {
    fn drop(&mut self) {
        self.locks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.project);
    }
}
/// User-facing Chinese reason for a ShotBatchServiceError: no bare codes or IDs.
pub(crate) fn batch_error_reason(
    error: &super::shot_batch_service::ShotBatchServiceError,
) -> String {
    use super::shot_batch_service::ShotBatchServiceError as E;
    match error {
        E::InvalidInput(message) => {
            if message.starts_with(crate::application::minimax_video_product_policy::REQUIRED) {
                "项目绑定的生成器版本不可用于新生成，请在项目生成器设置中重新选择".into()
            } else {
                chinese_reason(message)
            }
        }
        E::NotFound(_) => "项目不存在或已被删除".into(),
        E::Repository(_) => "数据库读写失败，请稍后重试".into(),
    }
}
/// Keeps Chinese explanations, strips internal IDs; English-only text becomes a generic hint.
pub(crate) fn chinese_reason(message: &str) -> String {
    let has_cjk = message
        .chars()
        .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
    if !has_cjk {
        return "正式输入校验未通过（参考素材或生成参数不符合生成器要求）".into();
    }
    let mut cleaned = message.to_owned();
    for prefix in [
        "ast_", "sht_", "prj_", "wfv_", "rcp_", "tsk_", "pbi_", "pbt_",
    ] {
        while let Some(start) = cleaned.find(prefix) {
            let end = cleaned[start..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                .map_or(cleaned.len(), |n| start + n);
            cleaned.replace_range(start..end, "");
        }
    }
    let cleaned = cleaned
        .trim_start_matches("INVALID_INPUT:")
        .trim()
        .trim_end_matches(['：', ':', '/'])
        .trim();
    if cleaned.is_empty() {
        "正式输入校验未通过".into()
    } else {
        cleaned.to_owned()
    }
}
fn stage_failure(stage: &str, code: &str, message: &str) -> ImportFailure {
    ImportFailure {
        stage: stage.into(),
        code: code.into(),
        message: message.into(),
    }
}
fn journal_error() -> ImportFailure {
    failure(
        "IMPORT_JOURNAL_UNAVAILABLE",
        "无法安全保存导入记录；请检查本机数据库，避免重复导入",
    )
}

fn reserve_import(
    plan: &Plan,
    rows: &[Row],
    files: &BTreeSet<String>,
    create_queue: bool,
) -> ImportReservation {
    ImportReservation {
        assets: files
            .iter()
            .map(|f| (f.clone(), crate::domain::AssetId::new().to_string()))
            .collect(),
        entities: rows
            .iter()
            .flat_map(|r| r.entity_names.iter())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|name| {
                plan.view
                    .characters
                    .iter()
                    .any(|e| e.name.as_str() == name.as_str() && e.action == "create")
            })
            .map(|name| (name.clone(), uuid::Uuid::new_v4().to_string()))
            .collect(),
        shots: rows
            .iter()
            .map(|_| format!("sht_{}", uuid::Uuid::new_v4()))
            .collect(),
        batch_id: create_queue.then(|| crate::domain::ProductionBatchId::new().as_str().to_owned()),
    }
}

fn source_failure(
    result: &mut ImportResult,
    error: super::source_asset_import_service::SourceAssetImportError,
) -> ImportFailure {
    if matches!(
        error,
        super::source_asset_import_service::SourceAssetImportError::AssetPersistence { .. }
    ) {
        // The existing importer owns file rollback but cannot attest every deletion.
        result.residual.unverified_file_cleanup = true;
        result.compensation_errors.push(CompensationError {
            target: "source-files".into(),
            id: "unconfirmed".into(),
            message: "素材存储发生错误；底层文件清理未能确认，请检查导入日志，不要直接重复导入。"
                .into(),
        });
    }
    stage_failure(
        "A",
        "SOURCE_IMPORT_FAILED",
        "素材导入失败，请检查项目存储和素材格式",
    )
}
fn selected_files(plan: &Plan, rows: &[Row]) -> Result<BTreeSet<String>, ImportFailure> {
    let mut files: BTreeSet<_> = rows
        .iter()
        .flat_map(|r| {
            r.first_frame
                .iter()
                .chain(r.last_frame.iter())
                .chain(r.references.iter())
                .chain(r.reference_videos.iter())
                .chain(r.reference_audios.iter())
        })
        .cloned()
        .collect();
    for name in rows.iter().flat_map(|r| r.entity_names.iter()) {
        if plan
            .view
            .characters
            .iter()
            .any(|e| e.name == *name && e.action == "create")
        {
            let entity = plan
                .manifest
                .characters
                .iter()
                .find(|e| e.name == *name)
                .ok_or_else(|| failure("STALE_PREVIEW", "实体计划不完整"))?;
            files.extend(entity.images.iter().cloned());
        }
    }
    if files.len() > 500 {
        return Err(failure(
            "REFERENCE_LIMIT",
            "本次选中镜头去重后的引用文件超过 500 个，请减少选择",
        ));
    }
    Ok(files)
}
mod commit;

#[cfg(test)]
mod tests;
