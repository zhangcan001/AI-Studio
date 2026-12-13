//! Explicit selected-video delivery. No database, Task or Queue writes.
use crate::application::{media_tool::resolve_media_tool, ports::DiskCapacityProbe};
use serde::Serialize;
use std::{
    fs::{self, OpenOptions},
    io,
    path::{Path, PathBuf},
};
#[derive(Debug)]
pub struct ExportSource {
    pub ordinal: i64,
    pub shot_id: String,
    pub shot_name: String,
    pub asset_id: String,
    pub path: Option<(PathBuf, String, u64)>,
    pub error: Option<String>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportEntry {
    pub ordinal: i64,
    pub shot_id: String,
    pub shot_name: String,
    pub asset_id: String,
    pub file_name: Option<String>,
    pub error: Option<String>,
}
#[derive(Debug, Clone, Copy, Default)]
pub struct ExportOptions {
    pub concat_video: bool,
    pub export_nle_timeline: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectedVideoExport {
    pub exported: usize,
    pub failed: usize,
    pub directory: String,
    pub entries: Vec<ExportEntry>,
    pub manifest_error: Option<String>,
    pub open_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merged_video: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merged_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edl_file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fcpxml_file: Option<String>,
    pub timeline_error: Option<String>,
}
/// Confirmation is tied to the exact current rejected set, not a blanket bypass.
pub fn check_review_confirmation(
    rejected: &[String],
    confirmed: Option<&[String]>,
) -> Result<(), super::error::ProductError> {
    use std::collections::BTreeSet;
    let actual = rejected.iter().collect::<BTreeSet<_>>();
    let expected = confirmed
        .unwrap_or_default()
        .iter()
        .collect::<BTreeSet<_>>();
    if actual == expected {
        return Ok(());
    }
    let mut error = super::error::ProductError::new(
        "EXPORT_REJECTED_CONFIRMATION_REQUIRED",
        "已选用视频包含已退回候选，请明确确认后导出。",
        None,
    );
    error.details.rejected_asset_ids = Some(rejected.to_vec());
    Err(error)
}

fn safe_name(value: &str) -> String {
    let name: String = value
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c))
        .take(60)
        .collect();
    let name = name.trim().trim_end_matches(['.', ' ']);
    if name.is_empty() {
        "镜头".into()
    } else {
        name.into()
    }
}
/// Validated sources only; create a new owned directory, never overwrite user files.
pub fn copy_selected_videos(
    parent: &Path,
    sources: &[ExportSource],
) -> io::Result<SelectedVideoExport> {
    copy_selected_videos_with_options(parent, sources, ExportOptions::default(), &|_| None)
}

pub fn copy_selected_videos_with_options(
    parent: &Path,
    sources: &[ExportSource],
    options: ExportOptions,
    capacity: &DiskCapacityProbe,
) -> io::Result<SelectedVideoExport> {
    if sources.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "没有已选用的视频",
        ));
    }
    let estimated_bytes: u64 = sources
        .iter()
        .filter_map(|source| source.path.as_ref().map(|(_, _, size)| *size))
        .sum();
    let required_bytes = if options.concat_video {
        estimated_bytes
            .saturating_mul(2)
            .saturating_add(32 * 1024 * 1024)
    } else {
        estimated_bytes.saturating_add(16 * 1024 * 1024)
    };
    if let Some(free_bytes) = capacity(parent) {
        if free_bytes < required_bytes {
            let need_mb = required_bytes / (1024 * 1024);
            let free_mb = free_bytes / (1024 * 1024);
            return Err(io::Error::new(
                io::ErrorKind::Other,
                format!("目标磁盘剩余空间不足（约需 {need_mb} MB，当前剩余 {free_mb} MB），请更换导出目录或清理磁盘。"),
            ));
        }
    }
    let directory = {
        let mut attempt = 0u32;
        loop {
            let short = &uuid::Uuid::new_v4().simple().to_string()[..8];
            let candidate = parent.join(format!("AI-Studio-selected-{short}"));
            match fs::create_dir(&candidate) {
                Ok(()) => break candidate,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempt < 16 => {
                    attempt += 1;
                }
                Err(e) => return Err(e),
            }
        }
    };
    // Receipt, editor timelines and FFmpeg all derive from the same project order.
    let mut ordered: Vec<_> = sources.iter().collect();
    ordered.sort_by(|left, right| {
        left.ordinal
            .cmp(&right.ordinal)
            .then_with(|| left.shot_id.cmp(&right.shot_id))
    });
    let mut entries = Vec::new();
    for source in ordered {
        let mut entry = ExportEntry {
            ordinal: source.ordinal,
            shot_id: source.shot_id.clone(),
            shot_name: source.shot_name.clone(),
            asset_id: source.asset_id.clone(),
            file_name: None,
            error: source.error.clone(),
        };
        if entry.error.is_none() {
            let result = (|| -> io::Result<String> {
                let (path, sha256, size) = source
                    .path
                    .as_ref()
                    .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "source unavailable"))?;
                let ext = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if !["mp4", "webm", "mov", "mkv", "avi"].contains(&ext.as_str()) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "unsupported video container",
                    ));
                }
                let file_name = format!(
                    "{:04}_{}.{}",
                    source.ordinal.saturating_add(1),
                    safe_name(&source.shot_name),
                    ext
                );
                let mut input = fs::File::open(path)?;
                let metadata = input.metadata()?;
                if !metadata.is_file() || metadata.len() == 0 {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file"));
                }
                if metadata.len() != *size {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "video size changed",
                    ));
                }
                publish_new_file(&directory, &file_name, |output| {
                    use sha2::{Digest, Sha256};
                    use std::io::{Read, Write};
                    let mut hash = Sha256::new();
                    let mut buffer = [0; 64 * 1024];
                    let mut copied = 0u64;
                    loop {
                        let count = input.read(&mut buffer)?;
                        if count == 0 {
                            break;
                        }
                        copied += count as u64;
                        if copied > *size {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "video size changed",
                            ));
                        }
                        hash.update(&buffer[..count]);
                        output.write_all(&buffer[..count])?;
                    }
                    if copied != *size
                        || !format!("{:x}", hash.finalize()).eq_ignore_ascii_case(sha256)
                    {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "video content changed",
                        ));
                    }
                    Ok(())
                })?;
                Ok(file_name)
            })();
            match result{Ok(name)=>entry.file_name=Some(name),Err(e)=>entry.error=Some(format!("视频复制失败（{:?}），请检查源文件、目录权限及剩余空间；同名未完成文件不可当作成功视频。",e.kind()))}
        }
        entries.push(entry);
    }
    let exported = entries
        .iter()
        .filter(|e| e.error.is_none() && e.file_name.is_some())
        .count();
    let manifest_result = publish_new_file(&directory, "export-manifest.json", |file| {
        serde_json::to_writer_pretty(
            file,
            &serde_json::json!({"format":"AI_STUDIO_SELECTED_VIDEOS_V1","entries":entries}),
        )
        .map_err(io::Error::from)
    });
    let exported_files: Vec<(&ExportEntry, String)> = entries
        .iter()
        .filter_map(|entry| {
            if entry.error.is_none() {
                entry.file_name.clone().map(|name| (entry, name))
            } else {
                None
            }
        })
        .collect();
    let probed_infos =
        if (options.export_nle_timeline || options.concat_video) && !exported_files.is_empty() {
            Some(
                exported_files
                    .iter()
                    .map(|(_, name)| probe_clip_stream_info(&directory.join(name)))
                    .collect::<Result<Vec<_>, _>>(),
            )
        } else {
            None
        };
    let (edl_file, fcpxml_file, timeline_error) =
        if options.export_nle_timeline && !exported_files.is_empty() {
            match probed_infos.as_ref() {
                Some(Ok(infos)) => match write_nle_timelines(&directory, &exported_files, infos) {
                    Ok((edl, xml)) => (edl, xml, None),
                    Err(error) => (None, None, Some(error)),
                },
                Some(Err(error)) => (None, None, Some(error.clone())),
                None => (None, None, None),
            }
        } else {
            (None, None, None)
        };
    let (merged_video, merged_error) = if options.concat_video && !exported_files.is_empty() {
        match probed_infos.as_ref() {
            Some(Ok(infos)) => concat_exported_videos(&directory, &exported_files, infos, capacity),
            Some(Err(error)) => (None, Some(error.clone())),
            None => (None, None),
        }
    } else {
        (None, None)
    };
    Ok(SelectedVideoExport {
        exported,
        failed: entries.len() - exported,
        directory: directory.to_string_lossy().into_owned(),
        entries,
        manifest_error: manifest_result
            .err()
            .map(|_| "导出映射清单写入失败；已复制视频保留，请勿误认为全部未导出。".into()),
        open_error: None,
        merged_video,
        merged_error,
        edl_file,
        fcpxml_file,
        timeline_error,
    })
}

fn configure_no_window(command: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}

#[derive(Clone, Debug)]
struct ClipStreamInfo {
    width: u32,
    height: u32,
    fps: FrameRate,
    has_audio: bool,
    duration: f64,
    copy_signature: Option<serde_json::Value>,
}

/// Reduced frames-per-second rational. Time values are always emitted from whole
/// frame counts, rather than by rounding the rate or accumulating float seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FrameRate {
    numerator: u32,
    denominator: u32,
}

impl FrameRate {
    const DEFAULT: Self = Self {
        numerator: 24,
        denominator: 1,
    };

    fn parse(raw: &str) -> Option<Self> {
        let (numerator, denominator): (u32, u32) = if let Some((n, d)) = raw.split_once('/') {
            (n.trim().parse().ok()?, d.trim().parse().ok()?)
        } else if let Some((whole, fraction)) = raw.trim().split_once('.') {
            let denom = 10u32.checked_pow(fraction.len().try_into().ok()?)?;
            (
                whole
                    .parse::<u32>()
                    .ok()?
                    .checked_mul(denom)?
                    .checked_add(fraction.parse().ok()?)?,
                denom,
            )
        } else {
            (raw.trim().parse().ok()?, 1)
        };
        if denominator == 0
            || numerator < denominator
            || u64::from(numerator) > 120 * u64::from(denominator)
        {
            return None;
        }
        let (mut a, mut b) = (numerator, denominator);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        Some(Self {
            numerator: numerator / a,
            denominator: denominator / a,
        })
    }

    fn seconds(self, frames: u64) -> String {
        format!(
            "{}/{}s",
            u128::from(frames) * u128::from(self.denominator),
            self.numerator
        )
    }

    fn frames(self, seconds: f64) -> u64 {
        (seconds * f64::from(self.numerator) / f64::from(self.denominator))
            .round()
            .max(1.0) as u64
    }

    fn nominal(self) -> u32 {
        (f64::from(self.numerator) / f64::from(self.denominator)).round() as u32
    }
}

impl std::fmt::Display for FrameRate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.denominator == 1 {
            write!(f, "{}", self.numerator)
        } else {
            write!(f, "{}/{}", self.numerator, self.denominator)
        }
    }
}

fn parse_ffprobe_fps(video: &serde_json::Value) -> FrameRate {
    ["avg_frame_rate", "r_frame_rate"]
        .iter()
        .find_map(|key| video[*key].as_str().and_then(FrameRate::parse))
        .unwrap_or(FrameRate::DEFAULT)
}

fn parse_clip_stream_info(value: &serde_json::Value) -> Result<ClipStreamInfo, String> {
    let streams = value["streams"].as_array().ok_or("缺少视频流信息")?;
    let video = streams
        .iter()
        .find(|v| v["codec_type"] == "video")
        .ok_or("未找到视频流")?;
    let duration = [video, &value["format"]]
        .iter()
        .find_map(|stream| {
            stream["duration"]
                .as_str()
                .and_then(|duration| duration.parse::<f64>().ok())
                .filter(|duration| duration.is_finite() && *duration > 0.0)
        })
        .ok_or("无法确定视频真实时长，已停止生成时间线或合片")?;
    let width = video["width"]
        .as_u64()
        .filter(|v| (2..=16384).contains(v))
        .ok_or("视频宽度不可用")? as u32;
    let height = video["height"]
        .as_u64()
        .filter(|v| (2..=16384).contains(v))
        .ok_or("视频高度不可用")? as u32;
    let complete = streams.iter().all(|v| {
        v["codec_name"].is_string()
            && v["time_base"].is_string()
            && v["extradata_hash"].is_string()
            && matches!(v["codec_type"].as_str(), Some("video" | "audio"))
    });
    let copy_signature = complete.then(|| {
        serde_json::Value::Array(
            streams
                .iter()
                .map(|v| {
                    let keys = [
                        "codec_type",
                        "codec_name",
                        "profile",
                        "level",
                        "width",
                        "height",
                        "pix_fmt",
                        "time_base",
                        "avg_frame_rate",
                        "extradata_hash",
                        "sample_rate",
                        "channels",
                        "channel_layout",
                        "color_range",
                        "color_space",
                        "color_transfer",
                        "color_primaries",
                    ];
                    serde_json::Value::Object(
                        keys.into_iter()
                            .map(|key| (key.to_owned(), v[key].clone()))
                            .collect(),
                    )
                })
                .collect(),
        )
    });
    Ok(ClipStreamInfo {
        width: width & !1,
        height: height & !1,
        fps: parse_ffprobe_fps(video),
        has_audio: streams.iter().any(|v| v["codec_type"] == "audio"),
        duration,
        copy_signature,
    })
}

// This path already runs on a blocking worker. Drain both pipes while waiting
// so a chatty media process cannot deadlock or consume unbounded memory.
fn media_output(
    command: &mut std::process::Command,
    budget: std::time::Duration,
) -> io::Result<std::process::Output> {
    use std::{
        io::Read,
        process::Stdio,
        thread,
        time::{Duration, Instant},
    };
    fn drain(mut reader: impl Read) -> io::Result<Vec<u8>> {
        let mut output = Vec::new();
        reader.by_ref().take(1024 * 1024).read_to_end(&mut output)?;
        io::copy(&mut reader, &mut io::sink())?;
        Ok(output)
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    thread::scope(|scope| {
        let stdout = scope.spawn(move || drain(stdout));
        let stderr = scope.spawn(move || drain(stderr));
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) if started.elapsed() < budget => thread::sleep(Duration::from_millis(25)),
                other => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(other.err().unwrap_or_else(|| {
                        io::Error::new(io::ErrorKind::TimedOut, "media process timed out")
                    }));
                }
            }
        };
        Ok(std::process::Output {
            status: status?,
            stdout: stdout
                .join()
                .map_err(|_| io::Error::other("stdout reader failed"))??,
            stderr: stderr
                .join()
                .map_err(|_| io::Error::other("stderr reader failed"))??,
        })
    })
}

fn probe_clip_stream_info(path: &Path) -> Result<ClipStreamInfo, String> {
    let mut command = std::process::Command::new(resolve_media_tool("ffprobe"));
    configure_no_window(&mut command);
    command
        .args([
            "-v",
            "error",
            "-show_streams",
            "-show_format",
            "-show_data_hash",
            "sha256",
            "-of",
            "json",
        ])
        .arg(path);
    let output =
        media_output(&mut command, std::time::Duration::from_secs(20)).map_err(|error| {
            if error.kind() == io::ErrorKind::TimedOut {
                "ffprobe 探测超时；单镜视频已保留，未生成时间线或合片".to_owned()
            } else {
                "未找到或无法启动 ffprobe；单镜视频已保留，未生成时间线或合片".to_owned()
            }
        })?;
    if !output.status.success() {
        return Err("视频信息探测失败，未生成不可靠的时间线或合片".into());
    }
    let value =
        serde_json::from_slice(&output.stdout).map_err(|_| "视频信息解析失败".to_owned())?;
    parse_clip_stream_info(&value)
}

fn streams_allow_copy(infos: &[ClipStreamInfo]) -> bool {
    infos.first().is_some_and(|first| {
        first.copy_signature.is_some()
            && infos
                .iter()
                .all(|info| info.copy_signature == first.copy_signature)
    })
}

fn format_edl_tc_frames(total_frames: u64, fps: u32) -> String {
    let fps = u64::from(fps.max(1));
    let f = total_frames % fps;
    let total_secs = total_frames / fps;
    let s = total_secs % 60;
    let m = (total_secs / 60) % 60;
    let h = total_secs / 3600;
    format!("{h:02}:{m:02}:{s:02}:{f:02}")
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn write_nle_timelines(
    directory: &Path,
    exported_files: &[(&ExportEntry, String)],
    infos: &[ClipStreamInfo],
) -> Result<(Option<String>, Option<String>), String> {
    let (edl, fcpxml) = nle_documents(directory, exported_files, infos)?;
    publish_new_file(directory, "timeline.edl", |file| {
        use std::io::Write;
        file.write_all(edl.as_bytes())
    })
    .map_err(|_| "无法写入 EDL 时间线".to_owned())?;
    publish_new_file(directory, "timeline.fcpxml", |file| {
        use std::io::Write;
        file.write_all(fcpxml.as_bytes())
    })
    .map_err(|_| "无法写入 FCPXML 时间线".to_owned())?;
    Ok((Some("timeline.edl".into()), Some("timeline.fcpxml".into())))
}

fn nle_documents(
    directory: &Path,
    exported_files: &[(&ExportEntry, String)],
    infos: &[ClipStreamInfo],
) -> Result<(String, String), String> {
    let fps = infos
        .first()
        .map(|info| info.fps)
        .unwrap_or(FrameRate::DEFAULT);
    let format_w = infos
        .first()
        .map(|info| info.width)
        .filter(|w| *w >= 2)
        .unwrap_or(1920);
    let format_h = infos
        .first()
        .map(|info| info.height)
        .filter(|h| *h >= 2)
        .unwrap_or(1080);
    // First clip fixes the record rate, matching the ffmpeg normalization path.
    // Each mixed-rate clip is quantized once to the nearest record frame.
    let frame_duration = fps.seconds(1);
    let clip_frame_counts: Vec<u64> = infos.iter().map(|info| fps.frames(info.duration)).collect();
    let mut edl = String::from("TITLE: AI Studio Timeline\nFCM: NON-DROP FRAME\n\n");
    if fps.denominator != 1 {
        edl.push_str(&format!("* TIMELINE RATE: {fps} FPS (NDF)\n\n"));
    }
    let mut rec_cursor_frames = 0u64;
    for (idx, ((entry, file_name), clip_frames)) in exported_files
        .iter()
        .zip(clip_frame_counts.iter())
        .enumerate()
    {
        let event_num = idx + 1;
        let src_in = format_edl_tc_frames(0, fps.nominal());
        let src_out = format_edl_tc_frames(*clip_frames, fps.nominal());
        let rec_in = format_edl_tc_frames(rec_cursor_frames, fps.nominal());
        rec_cursor_frames = rec_cursor_frames.saturating_add(*clip_frames);
        let rec_out = format_edl_tc_frames(rec_cursor_frames, fps.nominal());
        edl.push_str(&format!(
            "{event_num:03}  AX       V     C        {src_in} {src_out} {rec_in} {rec_out}\n* FROM CLIP NAME: {file_name}\n* COMMENT: {}\n\n",
            entry.shot_name.replace(['\r', '\n'], " ")
        ));
    }
    let mut source_formats_xml = String::new();
    let mut formats = vec![(fps, format_w, format_h)];
    let mut assets_xml = String::new();
    let mut clips_xml = String::new();
    let mut offset_frames = 0u64;
    for (idx, ((entry, file_name), clip_frames)) in exported_files
        .iter()
        .zip(clip_frame_counts.iter())
        .enumerate()
    {
        let asset_id = format!("r{}", infos.len() + idx + 2);
        let clip_frames = *clip_frames;
        let info = &infos[idx];
        let source_format = (info.fps, info.width, info.height);
        let source_format_id = match formats.iter().position(|format| *format == source_format) {
            Some(index) => format!("r{}", index + 1),
            None => {
                formats.push(source_format);
                let id = format!("r{}", formats.len());
                let frame_duration = info.fps.seconds(1);
                let (width, height) = (info.width, info.height);
                source_formats_xml.push_str(&format!(
                    "        <format id=\"{id}\" frameDuration=\"{frame_duration}\" width=\"{width}\" height=\"{height}\"/>\n",
                ));
                id
            }
        };
        let source_duration = info.fps.seconds(info.fps.frames(info.duration));
        let rate_conform = if info.fps == fps {
            ""
        } else {
            "<conform-rate frameSampling=\"nearest-neighbor\"/>"
        };
        let clip_duration = fps.seconds(clip_frames);
        let offset = fps.seconds(offset_frames);
        let abs_src = directory.join(file_name);
        let file_url = url::Url::from_file_path(&abs_src)
            .map_err(|_| "剪辑媒体路径不是有效的绝对路径".to_owned())?;
        assets_xml.push_str(&format!(
            "        <asset id=\"{asset_id}\" name=\"{}\" start=\"0s\" duration=\"{source_duration}\" format=\"{source_format_id}\" hasVideo=\"1\" hasAudio=\"{}\"><media-rep kind=\"original-media\" src=\"{}\"/></asset>\n",
            xml_escape(&entry.shot_name),
            if infos[idx].has_audio { "1" } else { "0" },
            xml_escape(file_url.as_str())
        ));
        clips_xml.push_str(&format!(
            "                        <asset-clip name=\"{}\" ref=\"{asset_id}\" offset=\"{offset}\" duration=\"{clip_duration}\" start=\"0s\">{rate_conform}</asset-clip>\n",
            xml_escape(&entry.shot_name)
        ));
        offset_frames = offset_frames.saturating_add(clip_frames);
    }
    let total_duration = fps.seconds(offset_frames);
    let fcpxml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE fcpxml>\n<fcpxml version=\"1.9\">\n    <resources>\n        <format id=\"r1\" frameDuration=\"{frame_duration}\" width=\"{format_w}\" height=\"{format_h}\"/>\n{source_formats_xml}{assets_xml}    </resources>\n    <library>\n        <event name=\"AI Studio Export\">\n            <project name=\"AI Studio Timeline\">\n                <sequence format=\"r1\" duration=\"{total_duration}\" tcStart=\"0s\" tcFormat=\"NDF\">\n                    <spine>\n{clips_xml}                    </spine>\n                </sequence>\n            </project>\n        </event>\n    </library>\n</fcpxml>\n"
    );
    Ok((edl, fcpxml))
}

mod merge;
use merge::concat_exported_videos;

fn publish_new_file(
    directory: &Path,
    name: &str,
    write: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> io::Result<()> {
    let short = &uuid::Uuid::new_v4().simple().to_string()[..8];
    let temporary = directory.join(format!(".{short}.part"));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = write(&mut file).and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| {
        let destination = directory.join(name);
        if destination.exists() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "export file already exists",
            ));
        }
        fs::rename(&temporary, destination)
    });
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}
/// Identity of the videos actually selected for export. Unselected shots never
/// participate; a name or ordinal change of a selected shot is a new identity.
pub fn export_selection_identity<'a, I>(
    selected: I,
) -> std::collections::BTreeMap<String, (String, String, i64)>
where
    I: IntoIterator<Item = (&'a str, &'a str, &'a str, i64)>,
{
    selected
        .into_iter()
        .map(|(shot_id, asset_id, name, ordinal)| {
            (
                shot_id.to_owned(),
                (asset_id.to_owned(), name.to_owned(), ordinal),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejected_export_requires_exact_fresh_confirmation() {
        let rejected = vec!["a".to_owned()];
        assert!(check_review_confirmation(&rejected, None).is_err());
        assert!(check_review_confirmation(&rejected, Some(&rejected)).is_ok());
        assert!(check_review_confirmation(&["a".into(), "b".into()], Some(&rejected)).is_err());
        assert!(check_review_confirmation(&[], Some(&rejected)).is_err());
        assert!(check_review_confirmation(&[], None).is_ok());
    }
    #[test]
    fn export_command_uses_nonblocking_native_picker_and_revalidates_before_copy() {
        let source = include_str!("../../commands/product/creation.rs");
        let command = source
            .split("pub async fn product_selected_videos_export(")
            .nth(1)
            .unwrap()
            .split("#[tauri::command")
            .next()
            .unwrap();
        assert!(!command.contains("blocking_pick_folder"));
        assert!(command.contains(".pick_folder("));
        assert!(command.contains("rx.await"));
        assert_eq!(command.matches("check_review_confirmation(").count(), 2);
        assert_eq!(command.matches("selected_video_export_sources(").count(), 2);
        assert!(
            command.find("current_selection != selection").unwrap()
                < command.find("copy_selected_videos_with_options(").unwrap()
        );
        assert!(
            command
                .find("selected_video_export_sources(&state, &project_id, &current_shots)")
                .unwrap()
                > command.find("current_selection != selection").unwrap()
        );
        assert!(command.contains("(asset.clone(), s.name.clone(), s.ordinal)"));
    }
    #[test]
    fn r57_r58_selection_identity_includes_name_and_ordinal_but_ignores_unselected_shots() {
        let selected = export_selection_identity([
            ("shot-a", "asset-a", "镜头一", 0),
            ("shot-c", "asset-c", "镜头三", 2),
        ]);
        let renamed = export_selection_identity([
            ("shot-a", "asset-a", "新名称", 0),
            ("shot-c", "asset-c", "镜头三", 2),
        ]);
        let reordered = export_selection_identity([
            ("shot-a", "asset-a", "镜头一", 1),
            ("shot-c", "asset-c", "镜头三", 2),
        ]);
        let unselected_tail_changed = export_selection_identity([
            ("shot-a", "asset-a", "镜头一", 0),
            ("shot-c", "asset-c", "镜头三", 2),
        ]);
        assert_ne!(selected, renamed);
        assert_ne!(selected, reordered);
        assert_eq!(selected, unselected_tail_changed);
        assert!(!selected.contains_key("shot-b"));
    }

    pub(super) fn source(ordinal: i64, name: &str, path: PathBuf) -> ExportSource {
        ExportSource {
            ordinal,
            shot_id: format!("shot-{ordinal}"),
            shot_name: name.into(),
            asset_id: format!("asset-{ordinal}"),
            path: {
                use sha2::{Digest, Sha256};
                let bytes = fs::read(&path).unwrap_or_default();
                Some((
                    path,
                    format!("{:x}", Sha256::digest(&bytes)),
                    bytes.len() as u64,
                ))
            },
            error: None,
        }
    }
    #[test]
    fn selected_video_delivery_preserves_shot_identity_bytes_and_private_path_boundary() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("source-a.mp4");
        let b = dir.path().join("source-b.webm");
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        let result = copy_selected_videos(
            dir.path(),
            &[source(2, "镜头三", a.clone()), source(8, "镜头九", b)],
        )
        .unwrap();
        assert_eq!(result.exported, 2);
        assert_eq!(result.failed, 0);
        let root = Path::new(&result.directory);
        assert_eq!(fs::read(root.join("0003_镜头三.mp4")).unwrap(), b"a");
        assert_eq!(fs::read(root.join("0009_镜头九.webm")).unwrap(), b"b");
        let text = fs::read_to_string(root.join("export-manifest.json")).unwrap();
        assert!(text.contains("shot-8"));
        assert!(!text.contains(&dir.path().to_string_lossy().to_string()));
        let next = copy_selected_videos(dir.path(), &[source(2, "镜头三", a.clone())]).unwrap();
        assert_ne!(result.directory, next.directory);
        assert_eq!(fs::read(a).unwrap(), b"a");
    }
    #[test]
    fn selected_video_export_uses_storyboard_order_even_when_input_is_scrambled() {
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("input.mp4");
        fs::write(&clip, b"fixture").unwrap();
        let receipt = copy_selected_videos(
            dir.path(),
            &[
                source(9, "10 · 结尾", clip.clone()),
                source(0, "01 · 开头", clip.clone()),
                source(1, "02 · 发展", clip),
            ],
        )
        .unwrap();
        assert_eq!(
            receipt
                .entries
                .iter()
                .map(|entry| entry.ordinal)
                .collect::<Vec<_>>(),
            [0, 1, 9]
        );
        let manifest =
            fs::read(Path::new(&receipt.directory).join("export-manifest.json")).unwrap();
        let manifest: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
        assert_eq!(manifest["entries"][0]["shotId"], "shot-0");
        assert_eq!(manifest["entries"][1]["shotId"], "shot-1");
        assert_eq!(manifest["entries"][2]["shotId"], "shot-9");
    }

    #[test]
    fn selected_video_delivery_reports_each_failure_and_sanitizes_names() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.mp4");
        fs::write(&a, b"data").unwrap();
        let result = copy_selected_videos(
            dir.path(),
            &[
                source(0, "../C:\"bad*", a),
                source(9, "missing", dir.path().join("missing.mp4")),
            ],
        )
        .unwrap();
        assert_eq!(result.exported, 1);
        assert_eq!(result.failed, 1);
        assert_eq!(result.entries[1].shot_id, "shot-9");
        assert!(result.entries[1].error.is_some());
        let name = result.entries[0].file_name.as_ref().unwrap();
        assert!(!name.contains('/'));
        assert!(!name.contains(':'));
        assert!(!name.contains('*'));
        assert!(copy_selected_videos(dir.path(), &[]).is_err());
    }
    #[test]
    fn rejects_replaced_video_and_removes_partial_output() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("video.mp4");
        fs::write(&path, b"original").unwrap();
        let item = source(0, "镜头", path.clone());
        fs::write(&path, b"replaced").unwrap();
        let receipt = copy_selected_videos(dir.path(), &[item]).unwrap();
        assert_eq!((receipt.exported, receipt.failed), (0, 1));
        let names: Vec<_> = fs::read_dir(receipt.directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["export-manifest.json"]);
    }
    #[test]
    fn r23_empty_video_is_a_failed_manifest_entry_not_success() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty.mp4");
        fs::write(&path, []).unwrap();
        let receipt = copy_selected_videos(dir.path(), &[source(0, "空视频", path)]).unwrap();
        assert_eq!(receipt.exported, 0);
        assert_eq!(receipt.failed, 1);
        assert!(receipt.entries[0].error.is_some());
        assert!(receipt.entries[0].file_name.is_none());
    }
    fn stream_fixture(codec: &str) -> serde_json::Value {
        serde_json::json!({"format":{"duration":"4.0"},"streams":[{"codec_type":"video","codec_name":codec,"width":128,"height":72,"time_base":"1/12288","extradata_hash":"SHA256:fixture","pix_fmt":"yuv420p"}]})
    }
    #[test]
    fn stream_copy_requires_codec_configuration_compatibility_not_just_dimensions() {
        let first = parse_clip_stream_info(&stream_fixture("h264")).unwrap();
        let other = parse_clip_stream_info(&stream_fixture("mpeg4")).unwrap();
        assert!(!streams_allow_copy(&[first.clone(), other]));
        assert!(streams_allow_copy(&[first.clone(), first]));
        let mut missing = stream_fixture("h264");
        missing["streams"][0]
            .as_object_mut()
            .unwrap()
            .remove("extradata_hash");
        assert!(!streams_allow_copy(&[
            parse_clip_stream_info(&missing).unwrap()
        ]));
    }
    #[test]
    fn missing_or_invalid_duration_is_an_error_never_a_fabricated_five_seconds() {
        for duration in ["", "N/A", "NaN", "0", "-2"] {
            let mut value = stream_fixture("h264");
            value["format"]["duration"] = serde_json::json!(duration);
            assert!(parse_clip_stream_info(&value).is_err());
        }
    }
    #[test]
    fn fcpxml_19_uses_media_representations_escaped_urls_and_actual_clip_lengths() {
        let temp = tempfile::tempdir().unwrap();
        let entry = ExportEntry {
            ordinal: 0,
            shot_id: "s".into(),
            shot_name: "shot".into(),
            asset_id: "a".into(),
            file_name: None,
            error: None,
        };
        let files = vec![
            (&entry, "one #1.mp4".into()),
            (&entry, "two.mp4".into()),
            (&entry, "three.mp4".into()),
        ];
        let (edl, xml) = nle_documents(
            temp.path(),
            &files,
            &[4.0, 6.0, 8.0]
                .into_iter()
                .enumerate()
                .map(|(i, duration)| ClipStreamInfo {
                    width: 128,
                    height: 72,
                    fps: FrameRate::DEFAULT,
                    has_audio: i == 1,
                    duration,
                    copy_signature: None,
                })
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(xml.contains("<media-rep kind=\"original-media\" src=\"file:///"));
        assert!(xml.contains("one%20%231.mp4"));
        assert!(xml.contains("duration=\"432/24s\""));
        assert!(edl.contains("00:00:18:00"));
        assert!(xml.contains("hasAudio=\"1\""));
        assert!(xml.contains("hasAudio=\"0\""));
    }
    #[test]
    fn fractional_rates_are_exact_and_mixed_clips_use_the_first_timeline_rate() {
        let temp = tempfile::tempdir().unwrap();
        let entry = ExportEntry {
            ordinal: 0,
            shot_id: "s".into(),
            shot_name: "shot".into(),
            asset_id: "a".into(),
            file_name: None,
            error: None,
        };
        let ntsc = FrameRate::parse("30000/1001").unwrap();
        let source = ClipStreamInfo {
            width: 1920,
            height: 1080,
            fps: ntsc,
            has_audio: false,
            duration: 150.0 * 1001.0 / 30000.0,
            copy_signature: None,
        };
        let files: Vec<_> = (0..100).map(|i| (&entry, format!("{i}.mp4"))).collect();
        let (edl, xml) = nle_documents(temp.path(), &files, &vec![source.clone(); 100]).unwrap();
        assert!(xml.contains("frameDuration=\"1001/30000s\""));
        assert!(xml.contains("duration=\"15015000/30000s\"")); // 500.5 seconds
        assert!(edl.contains("30000/1001 FPS"));
        assert_eq!(
            FrameRate::parse("24000/1001").unwrap().seconds(1),
            "1001/24000s"
        );
        assert_eq!(
            FrameRate::parse("60000/1001").unwrap().seconds(1),
            "1001/60000s"
        );
        let mixed = ClipStreamInfo {
            fps: FrameRate::parse("25").unwrap(),
            duration: 1.0,
            ..source.clone()
        };
        let (_, xml) = nle_documents(temp.path(), &files[..2], &[source, mixed]).unwrap();
        assert!(xml.contains("offset=\"150150/30000s\" duration=\"30030/30000s\""));
        assert!(xml.contains("frameDuration=\"1/25s\""));
        assert!(xml.contains("<conform-rate frameSampling=\"nearest-neighbor\"/>"));
    }

    #[test]
    #[ignore = "requires the local ffmpeg and ffprobe executables"]
    fn real_ffmpeg_mixed_rate_concat_retains_rational_output_rate() {
        let temp = tempfile::tempdir().unwrap();
        let entry = ExportEntry {
            ordinal: 0,
            shot_id: "s".into(),
            shot_name: "shot".into(),
            asset_id: "a".into(),
            file_name: None,
            error: None,
        };
        let mut infos = Vec::new();
        let mut files = Vec::new();
        for (name, rate, frames) in [("ntsc.mp4", "30000/1001", "150"), ("pal.mp4", "25", "25")] {
            let path = temp.path().join(name);
            let output = std::process::Command::new(resolve_media_tool("ffmpeg"))
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("color=size=64x64:rate={rate}"),
                    "-frames:v",
                    frames,
                    "-c:v",
                    "libx264",
                    "-threads",
                    "1",
                    "-pix_fmt",
                    "yuv420p",
                ])
                .arg(&path)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            infos.push(probe_clip_stream_info(&path).unwrap());
            files.push((&entry, name.to_owned()));
        }
        assert!(!streams_allow_copy(&infos));
        let (file, warning) = concat_exported_videos(temp.path(), &files, &infos, &|_| None);
        let file = file.unwrap_or_else(|| panic!("concat failed: {warning:?}"));
        let joined = probe_clip_stream_info(&temp.path().join(file)).unwrap();
        assert_eq!(joined.fps, FrameRate::parse("30000/1001").unwrap());
        assert_eq!(joined.fps.frames(joined.duration), 180);
    }

    #[test]
    fn nle_documents_preserve_clip_format_and_exact_frame_totals_without_drift() {
        let temp = tempfile::tempdir().unwrap();
        let entry = ExportEntry {
            ordinal: 0,
            shot_id: "s".into(),
            shot_name: "vertical".into(),
            asset_id: "a".into(),
            file_name: None,
            error: None,
        };
        let files = vec![
            (&entry, "c1.mp4".into()),
            (&entry, "c2.mp4".into()),
            (&entry, "c3.mp4".into()),
        ];
        // 3 * (2.016 * 30 = 60.48 -> 60 frames each = 180 frames), whereas round(6.048 * 30) = 181.
        let infos: Vec<ClipStreamInfo> = (0..3)
            .map(|_| ClipStreamInfo {
                width: 720,
                height: 1280,
                fps: FrameRate::parse("30/1").unwrap(),
                has_audio: false,
                duration: 2.016,
                copy_signature: None,
            })
            .collect();
        let (edl, xml) = nle_documents(temp.path(), &files, &infos).unwrap();
        assert!(xml.contains("width=\"720\" height=\"1280\""));
        assert!(xml.contains("frameDuration=\"1/30s\""));
        assert!(xml.contains("<sequence format=\"r1\" duration=\"180/30s\""));
        assert!(xml.contains("offset=\"120/30s\" duration=\"60/30s\""));
        assert!(edl.contains("00:00:00:00 00:00:02:00 00:00:04:00 00:00:06:00"));
    }
}
