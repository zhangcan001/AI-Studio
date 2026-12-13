use super::super::{
    copy_selected_videos_with_options, probe_clip_stream_info, tests::source, ExportOptions,
};
use super::*;

fn entry() -> ExportEntry {
    ExportEntry {
        ordinal: 0,
        shot_id: "s".into(),
        shot_name: "镜头".into(),
        asset_id: "a".into(),
        file_name: None,
        error: None,
    }
}

#[test]
fn maximum_length_relative_names_are_bounded_and_filters_are_never_inline() {
    let entry = entry();
    let name = format!("{}_{}.webm", i64::MIN, "🎬".repeat(60));
    let files = vec![(&entry, name); 1000];
    let long_root = PathBuf::from("超长路径 ".repeat(1000));
    for chunk in files.chunks(GROUP_SIZE) {
        let cmd = encode_command(
            Path::new("ffmpeg.exe"),
            &long_root,
            chunk,
            "-/filter_complex",
            FrameRate::DEFAULT,
            true,
            "group-999.mov",
        );
        assert_eq!(
            cmd.get_args().filter(|&arg| arg == "-i").count(),
            chunk.len()
        );
        assert!(cmd.get_args().any(|arg| arg == "filter.txt"));
        assert!(!cmd
            .get_args()
            .any(|arg| arg.to_string_lossy().contains("concat=n=")));
        assert!(command_units(&cmd) < 12_000);
    }
    let mut invalid = Command::new("not-started");
    invalid.arg("🎬".repeat(COMMAND_LIMIT / 2));
    let error = run(&mut invalid, Duration::from_secs(1)).unwrap_err();
    assert!(error.contains("命令过长") && error.contains("UTF-16"));
    assert!(unsupported_file_option(b"Unrecognized option '/filter_complex'.\nError splitting the argument list: Option not found"));
    assert!(!unsupported_file_option(
        b"Error initializing complex filters: Invalid data"
    ));
}

#[test]
fn silent_group_uses_global_audio_and_frame_settings_even_when_the_first_clip_is_elsewhere() {
    let target = ClipStreamInfo {
        width: 64,
        height: 64,
        fps: FrameRate::parse("30000/1001").unwrap(),
        has_audio: true,
        duration: 0.1,
        copy_signature: None,
    };
    let silent = ClipStreamInfo {
        width: 32,
        height: 18,
        fps: FrameRate::parse("25").unwrap(),
        has_audio: false,
        duration: 1.0,
        copy_signature: None,
    };
    let graph = normalization_filter(&[silent], &target, true);
    assert!(graph.contains("scale=64:64") && graph.contains("fps=30000/1001"));
    assert!(graph.contains("trim=end_frame=30") && graph.contains("anullsrc"));
    assert!(graph.contains("concat=n=1:v=1:a=1"));
}

fn cpu_output(tool: &str, cwd: &Path, args: &[&str]) -> Vec<u8> {
    let mut cmd = Command::new(resolve_media_tool(tool));
    configure_no_window(&mut cmd);
    cmd.current_dir(cwd).args(["-v", "error"]).args(args);
    let output = media_output(&mut cmd, Duration::from_secs(30)).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn fixture(dir: &Path, name: &str, color: &str, tone: bool) -> PathBuf {
    let video = if tone {
        format!("color=c={color}:s=32x32:r=30000/1001:d=0.1")
    } else {
        format!("color=c={color}:s=48x32:r=25:d=0.08")
    };
    let mut args = vec!["-nostdin", "-f", "lavfi", "-i", &video];
    if tone {
        args.extend([
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=700:sample_rate=48000:duration=0.1",
            "-c:a",
            "aac",
        ]);
    }
    args.extend([
        "-c:v", "libx264", "-threads", "1", "-pix_fmt", "yuv420p", name,
    ]);
    cpu_output("ffmpeg", dir, &args);
    dir.join(name)
}

#[test]
#[ignore = "requires the local ffmpeg and ffprobe executables"]
fn real_ffmpeg_hundred_shot_export_checks_each_splice_audio_and_cleanup() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("合片 长中文目录 豪华镜头".repeat(3));
    fs::create_dir(&home).unwrap();
    let white = fixture(&home, "white.mp4", "white", true);
    let grey = fixture(&home, "grey.mp4", "gray", true);
    let black = fixture(&home, "black.mp4", "black", false);
    // Reverse the sources to exercise the exact ordering/copy/probe/timeline/merge
    // service used by product_selected_videos_export. Change color at the group seam.
    let sources: Vec<_> = (0..100)
        .rev()
        .map(|idx| {
            let clip = if idx % 2 == 1 {
                &black
            } else if idx < 64 {
                &white
            } else {
                &grey
            };
            source(
                idx,
                &format!("第{idx}镜 # ' {}", "中文长镜头".repeat(14)),
                clip.clone(),
            )
        })
        .collect();
    let receipt = copy_selected_videos_with_options(
        &home,
        &sources,
        ExportOptions {
            concat_video: true,
            export_nle_timeline: true,
        },
        &|_| None,
    )
    .unwrap();
    assert_eq!((receipt.exported, receipt.failed), (100, 0));
    assert_eq!(
        receipt.merged_video.as_deref(),
        Some(MERGED),
        "{:?}",
        receipt.merged_error
    );
    assert!(receipt.timeline_error.is_none() && receipt.manifest_error.is_none());
    let dir = Path::new(&receipt.directory);
    let xml = fs::read_to_string(dir.join("timeline.fcpxml")).unwrap();
    assert!(xml.contains("duration=\"250250/30000s\""));
    assert!(xml.contains("offset=\"160160/30000s\""));
    assert!(dir.join("timeline.edl").is_file() && dir.join("export-manifest.json").is_file());
    assert_eq!(fs::read_dir(dir).unwrap().count(), 104);

    let data = cpu_output(
        "ffprobe",
        dir,
        &[
            "-show_entries",
            "stream=codec_type,codec_name,duration,nb_frames,avg_frame_rate",
            "-of",
            "json",
            MERGED,
        ],
    );
    let streams: serde_json::Value = serde_json::from_slice(&data).unwrap();
    let video = &streams["streams"][0];
    let audio = &streams["streams"][1];
    eprintln!("100 clips, 64+36: {streams}");
    assert_eq!(video["codec_name"], "h264");
    assert_eq!(video["nb_frames"], "250");
    assert_eq!(video["avg_frame_rate"], "30000/1001");
    assert_eq!(audio["codec_name"], "aac");
    let expected = 250.0 * 1001.0 / 30000.0;
    for stream in [video, audio] {
        let seconds = stream["duration"].as_str().unwrap().parse::<f64>().unwrap();
        assert!(
            (seconds - expected).abs() < 0.002,
            "duration mismatch: {streams}"
        );
    }

    // Decode the actual MP4 rather than inferring order and silence from metadata.
    let frames = cpu_output(
        "ffmpeg",
        dir,
        &[
            "-i",
            MERGED,
            "-an",
            "-vf",
            "scale=2:2,format=gray",
            "-vsync",
            "0",
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "-",
        ],
    );
    let pcm = cpu_output(
        "ffmpeg",
        dir,
        &[
            "-i", MERGED, "-vn", "-ac", "1", "-ar", "8000", "-f", "s16le", "-",
        ],
    );
    assert_eq!(frames.len(), 250 * 4);
    let mut cursor = 0;
    for idx in 0..100 {
        let tone = idx % 2 == 0;
        let size = if tone { 3 } else { 2 };
        let luma = if !tone {
            0
        } else if idx < 64 {
            255
        } else {
            128
        };
        let pixels = &frames[cursor * 4..(cursor + size) * 4];
        assert!(
            pixels.iter().all(|&y| y.abs_diff(luma) < 10),
            "shot {idx}: {pixels:?}"
        );
        let middle = (cursor * 2 + size) * 1001 * 8000 / 60000;
        let peak = pcm[(middle - 64) * 2..(middle + 64) * 2]
            .chunks_exact(2)
            .map(|pair| i16::from_le_bytes([pair[0], pair[1]]).unsigned_abs())
            .max()
            .unwrap();
        assert_eq!(peak > 500, tone, "shot {idx}: peak={peak}");
        cursor += size;
    }
}

#[test]
#[ignore = "requires the local ffmpeg and ffprobe executables"]
fn real_ffmpeg_failed_tail_group_preserves_earlier_deliverables_and_unrelated_files() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let video = fixture(dir, "one.mp4", "black", false);
    let mut info = probe_clip_stream_info(&video).unwrap();
    info.copy_signature = None;
    let entry = entry();
    let mut files = vec![(&entry, "one.mp4".to_owned()); GROUP_SIZE];
    files.push((&entry, "unavailable.mp4".into()));
    let keep = [
        "timeline.edl",
        "timeline.fcpxml",
        "export-manifest.json",
        ".concat-list.txt",
        MERGED,
    ];
    for name in keep {
        fs::write(dir.join(name), b"original").unwrap();
    }
    let (result, error) = concat_exported_videos(dir, &files, &vec![info; files.len()], &|_| None);
    assert!(result.is_none());
    assert!(error.unwrap().contains("unavailable.mp4"));
    assert_eq!(fs::read_dir(dir).unwrap().count(), keep.len() + 1);
    for name in keep {
        assert_eq!(fs::read(dir.join(name)).unwrap(), b"original");
    }
    assert!(video.is_file());
}
