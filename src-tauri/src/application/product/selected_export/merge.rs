//! Each job owns a fresh staging directory next to the exported clips. Only a
//! complete MP4 is published; no error path removes a clip, receipt or timeline.
use super::{
    configure_no_window, media_output, resolve_media_tool, streams_allow_copy, ClipStreamInfo,
    DiskCapacityProbe, ExportEntry, FrameRate,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{Duration, Instant},
};

const MERGED: &str = "AI-Studio-merged.mp4";
// A generated filename has <= 60 Unicode scalar values plus ordinal and suffix.
// Keeping paths relative and limiting concurrently open decoders also bounds
// the input arguments to < 11k UTF-16 units, independent of the export root.
const GROUP_SIZE: usize = 64;
const COMMAND_LIMIT: usize = 30_000;
const MERGE_BUDGET: Duration = Duration::from_secs(45 * 60);

pub(super) fn concat_exported_videos(
    directory: &Path,
    files: &[(&ExportEntry, String)],
    infos: &[ClipStreamInfo],
    capacity: &DiskCapacityProbe,
) -> (Option<String>, Option<String>) {
    match merge(directory, files, infos, capacity) {
        Ok(()) => (Some(MERGED.into()), None),
        Err(message) => (
            None,
            Some(format!("{message} 已导出的单镜、清单和时间线不受影响。")),
        ),
    }
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        // Never glob the destination. This UUID directory was created exclusively
        // by this invocation, and media_output reaps the process before return.
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn merge(
    directory: &Path,
    files: &[(&ExportEntry, String)],
    infos: &[ClipStreamInfo],
    capacity: &DiskCapacityProbe,
) -> Result<(), String> {
    if files.is_empty() || files.len() != infos.len() {
        return Err("合片清单与已探测的镜头数量不一致。".into());
    }
    let destination = directory.join(MERGED);
    let path = directory.join(format!(".merge-{}", uuid::Uuid::new_v4().simple()));
    fs::create_dir(&path).map_err(|_| "无法创建合片临时目录，请检查目标目录权限及剩余空间。")?;
    let scratch = Scratch(path);
    let work = &scratch.0;
    let ffmpeg = resolve_media_tool("ffmpeg");
    let publish = |name: &str| {
        if destination.try_exists().unwrap_or(true) {
            return Err("目标合片已存在或不可访问，未覆盖原文件。".to_owned());
        }
        fs::rename(work.join(name), &destination)
            .map_err(|_| "无法发布合片，请检查目标目录权限及文件占用。".to_owned())
    };

    // Preserve the stream-copy fast path for any number of compatible clips.
    if streams_allow_copy(infos) {
        let mut list = String::new();
        for (_, name) in files {
            let escaped = name.replace('\'', "'\\''");
            list.push_str(&format!("file '../{escaped}'\n"));
        }
        write_job_file(work, "copy.txt", &list)?;
        let mut cmd = command(&ffmpeg, work);
        cmd.args([
            "-f",
            "concat",
            "-safe",
            "0",
            "-i",
            "copy.txt",
            "-c",
            "copy",
            "-movflags",
            "+faststart",
            "copy.mp4",
        ]);
        let output = run(&mut cmd, Duration::from_secs(600))?;
        if output.status.success() && nonempty(work, "copy.mp4") {
            return publish("copy.mp4");
        }
        // Some containers cannot be copied to MP4 even with identical streams.
        let _ = fs::remove_file(work.join("copy.mp4"));
    }

    let target = &infos[0];
    let any_audio = infos.iter().any(|info| info.has_audio);
    let grouped = files.len() > GROUP_SIZE;
    let start = Instant::now();
    let remaining = || MERGE_BUDGET.saturating_sub(start.elapsed());
    let mut list = String::new();
    let mut staged_bytes = 0u64;
    for (index, (clips, group)) in files
        .chunks(GROUP_SIZE)
        .zip(infos.chunks(GROUP_SIZE))
        .enumerate()
    {
        let name = if grouped {
            format!("group-{index}.mov")
        } else {
            MERGED.into()
        };
        let graph = normalization_filter(group, target, any_audio);
        write_job_file(work, "filter.txt", &graph)?;
        let encode = |option: &str| {
            let mut cmd =
                encode_command(&ffmpeg, work, clips, option, target.fps, any_audio, &name);
            run(&mut cmd, remaining())
        };
        // FFmpeg 7.1 recommends the file-valued option; older releases only
        // understand the script spelling. Never retry a failed encode as legacy.
        let mut output = encode("-/filter_complex")?;
        if !output.status.success() && unsupported_file_option(&output.stderr) {
            output = encode("-filter_complex_script")?;
        }
        check_output(&output, work, &name)?;
        if grouped {
            // MOV's rounded container duration can drift across join points;
            // drive concat by the exact record-frame count, not the audio tail.
            let frames: u64 = group
                .iter()
                .map(|info| target.fps.frames(info.duration))
                .sum();
            let seconds =
                frames as f64 * f64::from(target.fps.denominator) / f64::from(target.fps.numerator);
            list.push_str(&format!("file '{name}'\nduration {seconds:.9}\n"));
            staged_bytes = staged_bytes.saturating_add(
                fs::metadata(work.join(&name))
                    .map_err(|_| "无法读取分组合片。")?
                    .len(),
            );
        }
    }
    if grouped {
        if capacity(directory).is_some_and(|free| free < staged_bytes) {
            return Err("目标盘空间不足，无法完成分组合片。请清理磁盘或更换导出目录。".into());
        }
        write_job_file(work, "groups.txt", &list)?;
        let mut cmd = command(&ffmpeg, work);
        cmd.args(["-f", "concat", "-i", "groups.txt", "-c:v", "copy"]);
        if any_audio {
            // Each group carries uncompressed audio. Encode AAC only once to
            // avoid introducing encoder priming/padding at every group boundary.
            cmd.args(["-af", "asetpts=N/SR/TB", "-c:a", "aac"]);
        }
        cmd.args(["-movflags", "+faststart", MERGED]);
        check_output(&run(&mut cmd, remaining())?, work, MERGED)?;
    }
    publish(MERGED)
}

fn write_job_file(work: &Path, name: &str, content: &str) -> Result<(), String> {
    fs::write(work.join(name), content)
        .map_err(|_| "无法写入合片临时文件，请检查目录权限与目标盘剩余空间。".into())
}

fn command(ffmpeg: &Path, work: &Path) -> Command {
    let mut cmd = Command::new(ffmpeg);
    configure_no_window(&mut cmd);
    cmd.current_dir(work)
        .args(["-n", "-nostdin", "-v", "error"]);
    cmd
}

fn encode_command(
    ffmpeg: &Path,
    work: &Path,
    clips: &[(&ExportEntry, String)],
    option: &str,
    fps: FrameRate,
    any_audio: bool,
    output: &str,
) -> Command {
    let mut cmd = command(ffmpeg, work);
    cmd.args(["-filter_complex_threads", "1"]);
    for (_, name) in clips {
        cmd.args(["-threads", "1", "-i"]).arg(format!("../{name}"));
    }
    cmd.args([
        option,
        "filter.txt",
        "-map",
        "[vout]",
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
    ]);
    if any_audio {
        cmd.args([
            "-map",
            "[aout]",
            "-c:a",
            if output == MERGED { "aac" } else { "pcm_s16le" },
        ]);
    }
    cmd.args(["-r", &fps.to_string(), "-threads", "2"]);
    if output == MERGED {
        cmd.args(["-movflags", "+faststart"]);
    }
    cmd.arg(output);
    cmd
}

fn unsupported_file_option(stderr: &[u8]) -> bool {
    let error = String::from_utf8_lossy(stderr);
    error.contains("Unrecognized option '/filter_complex'")
}

// Generated arguments never contain double quotes or trailing backslashes.
// Count spaces, surrounding quotes (even when optional) and the terminating NUL.
fn command_units(cmd: &Command) -> usize {
    std::iter::once(cmd.get_program())
        .chain(cmd.get_args())
        .map(|arg| arg.to_string_lossy().encode_utf16().count() + 3)
        .sum()
}

fn run(cmd: &mut Command, remaining: Duration) -> Result<Output, String> {
    let units = command_units(cmd);
    let length_message =
        || format!("FFmpeg 命令过长（约 {units} 个 UTF-16 单元），请缩短 FFmpeg 路径和镜头名称。");
    if units > COMMAND_LIMIT {
        return Err(length_message());
    }
    if remaining.is_zero() {
        return Err("FFmpeg 合片超时，请分批导出或降低视频分辨率。".into());
    }
    media_output(cmd, remaining).map_err(|err| match err.kind() {
        io::ErrorKind::TimedOut => "FFmpeg 合片超时，请分批导出或降低视频分辨率。".into(),
        io::ErrorKind::Interrupted => "FFmpeg 合片已中断。".into(),
        _ if err.raw_os_error() == Some(206) => length_message(),
        _ => "无法运行 FFmpeg，请检查软件安装和目录权限。".into(),
    })
}

fn nonempty(work: &Path, name: &str) -> bool {
    fs::metadata(work.join(name)).is_ok_and(|f| f.is_file() && f.len() > 0)
}
fn check_output(output: &Output, work: &Path, name: &str) -> Result<(), String> {
    if output.status.success() && nonempty(work, name) {
        return Ok(());
    }
    let reason: String = String::from_utf8_lossy(&output.stderr)
        .trim()
        .chars()
        .take(350)
        .collect();
    Err(format!(
        "FFmpeg 合片失败，请检查视频编码和目标盘空间。{reason}"
    ))
}

fn normalization_filter(
    infos: &[ClipStreamInfo],
    target: &ClipStreamInfo,
    any_audio: bool,
) -> String {
    let (target_w, target_h, target_fps) = (target.width, target.height, target.fps);
    let mut filter = String::new();
    let mut concat_inputs = String::new();
    for (idx, info) in infos.iter().enumerate() {
        let frames = target_fps.frames(info.duration);
        // Normalize each segment against the same frame count as its timeline
        // entry. A rounded-up short segment holds its last frame for at most
        // one output frame; timestamp rounding at a splice must not lose frames.
        filter.push_str(&format!(
            "[{idx}:v]setpts=PTS-STARTPTS,scale={target_w}:{target_h}:force_original_aspect_ratio=decrease,pad={target_w}:{target_h}:(ow-iw)/2:(oh-ih)/2,setsar=1,fps={target_fps}:eof_action=pass,tpad=stop_mode=clone:stop=1,trim=end_frame={frames},format=yuv420p[v{idx}];"
        ));
        if any_audio {
            let duration =
                frames as f64 * f64::from(target_fps.denominator) / f64::from(target_fps.numerator);
            if info.has_audio {
                filter.push_str(&format!(
                    "[{idx}:a]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,asetpts=PTS-STARTPTS,apad,atrim=duration={duration:.9}[a{idx}];"
                ));
            } else {
                filter.push_str(&format!(
                    "anullsrc=channel_layout=stereo:sample_rate=48000,atrim=duration={duration:.9}[a{idx}];"
                ));
            }
            concat_inputs.push_str(&format!("[v{idx}][a{idx}]"));
        } else {
            concat_inputs.push_str(&format!("[v{idx}]"));
        }
    }
    // concat emits timestamps in microseconds. Recount the output frames on
    // the exact record time base so the muxer cannot drop boundary frames.
    let time_base = format!("{}/{}", target_fps.denominator, target_fps.numerator);
    let n = infos.len();
    if any_audio {
        filter.push_str(&format!("{concat_inputs}concat=n={n}:v=1:a=1[vjoined][aout];[vjoined]settb={time_base},setpts=N[vout]"));
    } else {
        filter.push_str(&format!(
            "{concat_inputs}concat=n={n}:v=1:a=0,settb={time_base},setpts=N[vout]"
        ));
    }
    filter
}

#[cfg(test)]
mod tests;
