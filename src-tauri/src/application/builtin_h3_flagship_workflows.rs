//! Four curated flagship MiniMax H3 runtime packages tuned for local RTX 5060 Ti (16GB SM120)
//! + ComfyUI 0.48.0:
//! 1. `minimax_h3_reference_selflift_cinema_1_0_0`: Cinema Ref2VA with SelfLift progressive
//!    resolution (6 low-res + 4 high-res steps via H3 LMS latent upscaler) + SM120 Spark fidelity.
//! 2. `minimax_h3_reference_action_apex_1_0_0`: High-dynamic Action/VFX Ref2VA with BUNNY
//!    ActionLogic Semantic Bridge, Motion Repair V2, Wushu Spatial Physics, Speed Slider, and
//!    SelfLift 3D Conv latent upscaler.
//! 3. `minimax_h3_reference_audiolock_dialogue_1_0_0`: Audio-First Dialogue Ref2VA using
//!    MiniMaxH3NativeAudioLock (locks user/TTS audio cleanly in AV latent and muxes exact audio).
//! 4. `minimax_h3_fl2va_first_last_selflift_1_0_0`: First+Last Frame FL2VA with exact trimmed-end
//!    MiniMaxH3AddGuide anchoring + SelfLift 3D Conv progressive upscaling.

pub(super) mod selflift_cinema {
    pub(crate) const MANIFEST: &str = r####"schema_version: 1
id: wfl_minimax_h3_reference_selflift_cinema
name: MiniMax H3 电影质感 · SelfLift 渐进高清（10步）
workflow_version: 1.0.0
recipe_version: 1.0.0
category: video
mode: ref2va
"####;

    pub(crate) const RECIPE: &str = r####"schema_version: 1
id: rcp_minimax_h3_reference_selflift_cinema_1_0_0
name: MiniMax H3 电影质感 · SelfLift 渐进高清（10步）
workflow:
  file: workflow_api.json
inputs:
  duration_seconds:
    type: integer
    label: Duration (seconds)
    required: true
    default: 6
    min: 4
    max: 11
    step: 1
  prompt:
    type: textarea
    label: Prompt
    required: true
    default: ""
  reference_images:
    type: images
    label: Reference images (Picture 1–9)
    required: false
    min_items: 0
    max_items: 9
  reference_videos:
    type: videos
    label: Reference videos
    required: false
    min_items: 0
    max_items: 3
  reference_audios:
    type: audios
    label: Reference audios
    required: false
    min_items: 0
    max_items: 3
  width:
    type: integer
    label: Width
    required: true
    default: 1344
    min: 32
    max: 2048
    step: 32
  height:
    type: integer
    label: Height
    required: true
    default: 768
    min: 32
    max: 2048
    step: 32
  seed:
    type: seed
    label: Seed
    default: random
    min: 0
    max: 1125899906842624
bindings:
  - source: duration_seconds
    target:
      node: "132"
      input: value
  - source: prompt
    target:
      node: "138"
      input: value
  - source: reference_images
    item: 0
    target:
      node: "149"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_0
  - source: reference_images
    item: 1
    target:
      node: "150"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_1
  - source: reference_images
    item: 2
    target:
      node: "201"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_2
  - source: reference_images
    item: 3
    target:
      node: "202"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_3
  - source: reference_images
    item: 4
    target:
      node: "203"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_4
  - source: reference_images
    item: 5
    target:
      node: "204"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_5
  - source: reference_images
    item: 6
    target:
      node: "205"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_6
  - source: reference_images
    item: 7
    target:
      node: "206"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_7
  - source: reference_images
    item: 8
    target:
      node: "207"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_8
  - source: reference_videos
    item: 0
    target:
      node: "40"
      input: file
    clear_targets:
      - node: "136"
        input: ref_videos.ref_video_0
      - node: "136"
        input: ref_video_audios.ref_video_audio_0
  - source: reference_videos
    item: 1
    target:
      node: "42"
      input: file
    clear_targets:
      - node: "136"
        input: ref_videos.ref_video_1
      - node: "136"
        input: ref_video_audios.ref_video_audio_1
  - source: reference_videos
    item: 2
    target:
      node: "44"
      input: file
    clear_targets:
      - node: "136"
        input: ref_videos.ref_video_2
      - node: "136"
        input: ref_video_audios.ref_video_audio_2
  - source: reference_audios
    item: 0
    target:
      node: "50"
      input: audio
    clear_targets:
      - node: "136"
        input: ref_audios.ref_audio_0
  - source: reference_audios
    item: 1
    target:
      node: "51"
      input: audio
    clear_targets:
      - node: "136"
        input: ref_audios.ref_audio_1
  - source: reference_audios
    item: 2
    target:
      node: "52"
      input: audio
    clear_targets:
      - node: "136"
        input: ref_audios.ref_audio_2
  - source: width
    target:
      node: "136"
      input: width
  - source: height
    target:
      node: "136"
      input: height
  - source: seed
    target:
      node: "125"
      input: seed
outputs:
  - id: generated_video
    type: video
    node: "92"
    required: true
"####;

    pub(crate) const WORKFLOW: &str = r####"{
  "40": {
    "inputs": { "file": "__AI_STUDIO_OPTIONAL__.mp4" },
    "class_type": "LoadVideo"
  },
  "41": {
    "inputs": { "video": ["40", 0] },
    "class_type": "GetVideoComponents"
  },
  "42": {
    "inputs": { "file": "__AI_STUDIO_OPTIONAL__.mp4" },
    "class_type": "LoadVideo"
  },
  "43": {
    "inputs": { "video": ["42", 0] },
    "class_type": "GetVideoComponents"
  },
  "44": {
    "inputs": { "file": "__AI_STUDIO_OPTIONAL__.mp4" },
    "class_type": "LoadVideo"
  },
  "45": {
    "inputs": { "video": ["44", 0] },
    "class_type": "GetVideoComponents"
  },
  "50": {
    "inputs": { "audio": "__AI_STUDIO_OPTIONAL__.wav" },
    "class_type": "LoadAudio"
  },
  "51": {
    "inputs": { "audio": "__AI_STUDIO_OPTIONAL__.wav" },
    "class_type": "LoadAudio"
  },
  "52": {
    "inputs": { "audio": "__AI_STUDIO_OPTIONAL__.wav" },
    "class_type": "LoadAudio"
  },
  "92": {
    "inputs": {
      "filename_prefix": "video/MiniMax_H3_Cinema_SelfLift",
      "format": "auto",
      "format.codec": "auto",
      "codec": "auto",
      "video": ["130", 0]
    },
    "class_type": "SaveVideo"
  },
  "119": {
    "inputs": { "vae_name": "minmaxh3\\minimax_h3_lynnreal_light_vae_int8_convrot.safetensors" },
    "class_type": "VAELoader"
  },
  "120": {
    "inputs": { "vae_name": "minmaxh3\\minimax_h3_audio_vae_fp32.safetensors" },
    "class_type": "VAELoader"
  },
  "121": {
    "inputs": { "samples": ["125", 0], "vae": ["120", 0] },
    "class_type": "VAEDecodeAudio"
  },
  "122": {
    "inputs": { "samples": ["125", 0], "vae": ["119", 0] },
    "class_type": "VAEDecode"
  },
  "123": {
    "inputs": { "sampler_name": "euler" },
    "class_type": "KSamplerSelect"
  },
  "125": {
    "inputs": {
      "model": ["157", 0],
      "positive": ["136", 0],
      "negative": ["139", 0],
      "vae": ["119", 0],
      "latent_image": ["136", 1],
      "sampler": ["123", 0],
      "sigmas": ["147", 0],
      "seed": 0,
      "cfg": 1.0,
      "transition_step": 6,
      "lowres_scale": 0.55,
      "rho": 0.0,
      "w_min": 0.5,
      "w_max": 1.0,
      "upscaler_model": "minmaxh3\\h3_upscaler_lms_v0.1.safetensors",
      "highres_tiling": false,
      "upscaler_unload": true
    },
    "class_type": "SelfLiftH3Sampler"
  },
  "127": {
    "inputs": {
      "unet_name": "minmaxh3\\minimax_h3_hybrid_fl2va_ref2va_b25-49-int8.safetensors",
      "weight_dtype": "default"
    },
    "class_type": "UNETLoader"
  },
  "128": {
    "inputs": {
      "clip_name": "minmaxh3\\qwen3vl_32b_minimax_h3_nvfp4_awq.safetensors",
      "type": "minimax",
      "device": "default"
    },
    "class_type": "CLIPLoader"
  },
  "130": {
    "inputs": {
      "fps": 24,
      "bit_depth": 8,
      "color_space": "sRGB",
      "chroma_subsampling": "none",
      "codec": "none",
      "images": ["161", 0],
      "audio": ["162", 0]
    },
    "class_type": "CreateVideo"
  },
  "131": {
    "inputs": {
      "expression": "max(5, round(a * 24)) + (5 - (max(5, round(a * 24)) % 17)) % 17",
      "values.a": ["132", 0]
    },
    "class_type": "ComfyMathExpression"
  },
  "132": {
    "inputs": { "value": 6 },
    "class_type": "PrimitiveFloat"
  },
  "136": {
    "inputs": {
      "width": 1344,
      "height": 768,
      "ref_image_size": "match",
      "clip": ["128", 0],
      "prompt": ["138", 0],
      "length": ["131", 1],
      "vae": ["119", 0],
      "audio_vae": ["120", 0],
      "ref_images.ref_image_0": ["149", 0],
      "ref_images.ref_image_1": ["150", 0],
      "ref_images.ref_image_2": ["201", 0],
      "ref_images.ref_image_3": ["202", 0],
      "ref_images.ref_image_4": ["203", 0],
      "ref_images.ref_image_5": ["204", 0],
      "ref_images.ref_image_6": ["205", 0],
      "ref_images.ref_image_7": ["206", 0],
      "ref_images.ref_image_8": ["207", 0],
      "ref_videos.ref_video_0": ["41", 0],
      "ref_video_audios.ref_video_audio_0": ["41", 1],
      "ref_videos.ref_video_1": ["43", 0],
      "ref_video_audios.ref_video_audio_1": ["43", 1],
      "ref_videos.ref_video_2": ["45", 0],
      "ref_video_audios.ref_video_audio_2": ["45", 1],
      "ref_audios.ref_audio_0": ["50", 0],
      "ref_audios.ref_audio_1": ["51", 0],
      "ref_audios.ref_audio_2": ["52", 0]
    },
    "class_type": "MiniMaxH3ReferenceToVideo"
  },
  "138": {
    "inputs": { "value": "" },
    "class_type": "PrimitiveStringMultiline"
  },
  "139": {
    "inputs": { "conditioning": ["136", 0] },
    "class_type": "ConditioningZeroOut"
  },
  "145": {
    "inputs": {
      "lora_name": "minmanH3\\minimax_h3_dmad_full_dareties_v4_step600_comfy_fro.safetensors",
      "strength_model": 0.8,
      "model": ["127", 0]
    },
    "class_type": "LoraLoaderModelOnly"
  },
  "147": {
    "inputs": {
      "scheduler": "simple",
      "steps": 10,
      "denoise": 1,
      "model": ["157", 0]
    },
    "class_type": "BasicScheduler"
  },
  "149": {
    "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" },
    "class_type": "LoadImage"
  },
  "150": {
    "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" },
    "class_type": "LoadImage"
  },
  "151": {
    "inputs": { "model": ["145", 0], "head_chunks": 4 },
    "class_type": "MiniMaxLowVRAMAttention"
  },
  "152": {
    "inputs": { "model": ["151", 0], "chunks": 2, "seq_threshold": 4096 },
    "class_type": "MiniMaxChunkFeedForward"
  },
  "156": {
    "inputs": {
      "model": ["152", 0],
      "mode": "fidelity",
      "steps": 10,
      "warmup_mode": "warmup_ratio",
      "warmup_ratio": 0.2,
      "warmup_steps": 2,
      "topk_mode": "topk_ratio",
      "topk_ratio": 0.2,
      "topk_blocks": 228,
      "dense_layers": 1,
      "min_tokens": 12288,
      "strict": false,
      "dense_backend": "inherit",
      "tail_granularity": "query",
      "reblock_layout": "q_reuse_k",
      "sparse_scope": "target-video",
      "producer_chunk": 16384
    },
    "class_type": "MiniMaxH3SparkAttentionSM120"
  },
  "157": {
    "inputs": {
      "model": ["156", 0],
      "shift_video": 12.0,
      "shift_audio": 3.0
    },
    "class_type": "MiniMaxH3SigmaShift"
  },
  "160": {
    "inputs": { "expression": "round(a * 24)", "values.a": ["132", 0] },
    "class_type": "ComfyMathExpression"
  },
  "161": {
    "inputs": { "image": ["122", 0], "batch_index": 0, "length": ["160", 1] },
    "class_type": "ImageFromBatch"
  },
  "162": {
    "inputs": { "audio": ["121", 0], "start_index": 0, "duration": ["132", 0] },
    "class_type": "TrimAudioDuration"
  },
  "201": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "202": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "203": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "204": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "205": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "206": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "207": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" }
}
"####;
}

pub(super) mod action_apex {
    pub(crate) const MANIFEST: &str = r####"schema_version: 1
id: wfl_minimax_h3_reference_action_apex
name: MiniMax H3 武戏大动态 · 语义桥+防崩精修（10步）
workflow_version: 1.0.0
recipe_version: 1.0.0
category: video
mode: ref2va
"####;

    pub(crate) const RECIPE: &str = r####"schema_version: 1
id: rcp_minimax_h3_reference_action_apex_1_0_0
name: MiniMax H3 武戏大动态 · 语义桥+防崩精修（10步）
workflow:
  file: workflow_api.json
inputs:
  duration_seconds:
    type: integer
    label: Duration (seconds)
    required: true
    default: 6
    min: 4
    max: 11
    step: 1
  prompt:
    type: textarea
    label: Prompt
    required: true
    default: ""
  reference_images:
    type: images
    label: Reference images (Picture 1–9)
    required: false
    min_items: 0
    max_items: 9
  reference_videos:
    type: videos
    label: Reference videos
    required: false
    min_items: 0
    max_items: 3
  reference_audios:
    type: audios
    label: Reference audios
    required: false
    min_items: 0
    max_items: 3
  width:
    type: integer
    label: Width
    required: true
    default: 1344
    min: 32
    max: 2048
    step: 32
  height:
    type: integer
    label: Height
    required: true
    default: 768
    min: 32
    max: 2048
    step: 32
  motion_repair:
    type: number
    label: Motion Repair V2 强度
    required: false
    default: 0.35
    min: 0.0
    max: 1.0
    step: 0.05
  combat_physics:
    type: number
    label: 武术空间物理 LoRA 强度
    required: false
    default: 0.45
    min: 0.0
    max: 1.0
    step: 0.05
  motion_speed:
    type: number
    label: 动态速度滑块
    required: false
    default: 1.2
    min: -2.0
    max: 3.5
    step: 0.1
  action_bridge_alpha:
    type: number
    label: 动作逻辑语义桥 Alpha
    required: false
    default: 0.12
    min: 0.0
    max: 0.5
    step: 0.02
  seed:
    type: seed
    label: Seed
    default: random
    min: 0
    max: 1125899906842624
bindings:
  - source: duration_seconds
    target:
      node: "132"
      input: value
  - source: prompt
    target:
      node: "138"
      input: value
  - source: reference_images
    item: 0
    target:
      node: "149"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_0
  - source: reference_images
    item: 1
    target:
      node: "150"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_1
  - source: reference_images
    item: 2
    target:
      node: "201"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_2
  - source: reference_images
    item: 3
    target:
      node: "202"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_3
  - source: reference_images
    item: 4
    target:
      node: "203"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_4
  - source: reference_images
    item: 5
    target:
      node: "204"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_5
  - source: reference_images
    item: 6
    target:
      node: "205"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_6
  - source: reference_images
    item: 7
    target:
      node: "206"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_7
  - source: reference_images
    item: 8
    target:
      node: "207"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_8
  - source: reference_videos
    item: 0
    target:
      node: "40"
      input: file
    clear_targets:
      - node: "136"
        input: ref_videos.ref_video_0
      - node: "136"
        input: ref_video_audios.ref_video_audio_0
  - source: reference_videos
    item: 1
    target:
      node: "42"
      input: file
    clear_targets:
      - node: "136"
        input: ref_videos.ref_video_1
      - node: "136"
        input: ref_video_audios.ref_video_audio_1
  - source: reference_videos
    item: 2
    target:
      node: "44"
      input: file
    clear_targets:
      - node: "136"
        input: ref_videos.ref_video_2
      - node: "136"
        input: ref_video_audios.ref_video_audio_2
  - source: reference_audios
    item: 0
    target:
      node: "50"
      input: audio
    clear_targets:
      - node: "136"
        input: ref_audios.ref_audio_0
  - source: reference_audios
    item: 1
    target:
      node: "51"
      input: audio
    clear_targets:
      - node: "136"
        input: ref_audios.ref_audio_1
  - source: reference_audios
    item: 2
    target:
      node: "52"
      input: audio
    clear_targets:
      - node: "136"
        input: ref_audios.ref_audio_2
  - source: width
    target:
      node: "136"
      input: width
  - source: height
    target:
      node: "136"
      input: height
  - source: motion_repair
    target:
      node: "146"
      input: strength_model
  - source: combat_physics
    target:
      node: "148"
      input: strength_model
  - source: motion_speed
    target:
      node: "153"
      input: strength_model
  - source: action_bridge_alpha
    target:
      node: "158"
      input: alpha
  - source: seed
    target:
      node: "125"
      input: seed
outputs:
  - id: generated_video
    type: video
    node: "92"
    required: true
"####;

    pub(crate) const WORKFLOW: &str = r####"{
  "40": { "inputs": { "file": "__AI_STUDIO_OPTIONAL__.mp4" }, "class_type": "LoadVideo" },
  "41": { "inputs": { "video": ["40", 0] }, "class_type": "GetVideoComponents" },
  "42": { "inputs": { "file": "__AI_STUDIO_OPTIONAL__.mp4" }, "class_type": "LoadVideo" },
  "43": { "inputs": { "video": ["42", 0] }, "class_type": "GetVideoComponents" },
  "44": { "inputs": { "file": "__AI_STUDIO_OPTIONAL__.mp4" }, "class_type": "LoadVideo" },
  "45": { "inputs": { "video": ["44", 0] }, "class_type": "GetVideoComponents" },
  "50": { "inputs": { "audio": "__AI_STUDIO_OPTIONAL__.wav" }, "class_type": "LoadAudio" },
  "51": { "inputs": { "audio": "__AI_STUDIO_OPTIONAL__.wav" }, "class_type": "LoadAudio" },
  "52": { "inputs": { "audio": "__AI_STUDIO_OPTIONAL__.wav" }, "class_type": "LoadAudio" },
  "92": {
    "inputs": {
      "filename_prefix": "video/MiniMax_H3_Action_Apex",
      "format": "auto",
      "format.codec": "auto",
      "codec": "auto",
      "video": ["130", 0]
    },
    "class_type": "SaveVideo"
  },
  "119": {
    "inputs": { "vae_name": "minmaxh3\\minimax_h3_video_vae_int8_convrot.safetensors" },
    "class_type": "VAELoader"
  },
  "120": {
    "inputs": { "vae_name": "minmaxh3\\minimax_h3_audio_vae_fp32.safetensors" },
    "class_type": "VAELoader"
  },
  "121": {
    "inputs": { "samples": ["125", 0], "vae": ["120", 0] },
    "class_type": "VAEDecodeAudio"
  },
  "122": {
    "inputs": { "samples": ["125", 0], "vae": ["119", 0] },
    "class_type": "VAEDecode"
  },
  "123": {
    "inputs": { "sampler_name": "euler" },
    "class_type": "KSamplerSelect"
  },
  "125": {
    "inputs": {
      "model": ["157", 0],
      "positive": ["159", 0],
      "negative": ["139", 0],
      "vae": ["119", 0],
      "latent_image": ["136", 1],
      "sampler": ["123", 0],
      "sigmas": ["147", 0],
      "seed": 0,
      "cfg": 1.0,
      "transition_step": 6,
      "lowres_scale": 0.6,
      "rho": 0.0,
      "w_min": 0.5,
      "w_max": 1.0,
      "upscaler_model": "minmaxh3\\minimax_h3_latent_upscaler_3d_conv_v1_fp16.safetensors",
      "highres_tiling": false,
      "upscaler_unload": true
    },
    "class_type": "SelfLiftH3Sampler"
  },
  "127": {
    "inputs": {
      "unet_name": "minmaxh3\\minimax_h3_hybrid_fl2va_ref2va_b25-49-int8.safetensors",
      "weight_dtype": "default"
    },
    "class_type": "UNETLoader"
  },
  "128": {
    "inputs": {
      "clip_name": "minmaxh3\\qwen3vl_32b_minimax_h3_nvfp4_awq.safetensors",
      "type": "minimax",
      "device": "default"
    },
    "class_type": "CLIPLoader"
  },
  "130": {
    "inputs": {
      "fps": 24,
      "bit_depth": 8,
      "color_space": "sRGB",
      "chroma_subsampling": "none",
      "codec": "none",
      "images": ["161", 0],
      "audio": ["162", 0]
    },
    "class_type": "CreateVideo"
  },
  "131": {
    "inputs": {
      "expression": "max(5, round(a * 24)) + (5 - (max(5, round(a * 24)) % 17)) % 17",
      "values.a": ["132", 0]
    },
    "class_type": "ComfyMathExpression"
  },
  "132": {
    "inputs": { "value": 6 },
    "class_type": "PrimitiveFloat"
  },
  "136": {
    "inputs": {
      "width": 1344,
      "height": 768,
      "ref_image_size": "match",
      "clip": ["128", 0],
      "prompt": ["138", 0],
      "length": ["131", 1],
      "vae": ["119", 0],
      "audio_vae": ["120", 0],
      "ref_images.ref_image_0": ["149", 0],
      "ref_images.ref_image_1": ["150", 0],
      "ref_images.ref_image_2": ["201", 0],
      "ref_images.ref_image_3": ["202", 0],
      "ref_images.ref_image_4": ["203", 0],
      "ref_images.ref_image_5": ["204", 0],
      "ref_images.ref_image_6": ["205", 0],
      "ref_images.ref_image_7": ["206", 0],
      "ref_images.ref_image_8": ["207", 0],
      "ref_videos.ref_video_0": ["41", 0],
      "ref_video_audios.ref_video_audio_0": ["41", 1],
      "ref_videos.ref_video_1": ["43", 0],
      "ref_video_audios.ref_video_audio_1": ["43", 1],
      "ref_videos.ref_video_2": ["45", 0],
      "ref_video_audios.ref_video_audio_2": ["45", 1],
      "ref_audios.ref_audio_0": ["50", 0],
      "ref_audios.ref_audio_1": ["51", 0],
      "ref_audios.ref_audio_2": ["52", 0]
    },
    "class_type": "MiniMaxH3ReferenceToVideo"
  },
  "138": {
    "inputs": { "value": "" },
    "class_type": "PrimitiveStringMultiline"
  },
  "139": {
    "inputs": { "conditioning": ["159", 0] },
    "class_type": "ConditioningZeroOut"
  },
  "145": {
    "inputs": {
      "lora_name": "minmanH3\\minimax_h3_dmad_full_dareties_v4_step600_comfy_fro.safetensors",
      "strength_model": 0.8,
      "model": ["127", 0]
    },
    "class_type": "LoraLoaderModelOnly"
  },
  "146": {
    "inputs": {
      "lora_name": "minmanH3\\Motion_Repair_V2.safetensors",
      "strength_model": 0.35,
      "model": ["145", 0]
    },
    "class_type": "LoraLoaderModelOnly"
  },
  "147": {
    "inputs": {
      "scheduler": "simple",
      "steps": 10,
      "denoise": 1,
      "model": ["157", 0]
    },
    "class_type": "BasicScheduler"
  },
  "148": {
    "inputs": {
      "lora_name": "minmanH3\\wushu_spatial_physics_v2_1000_pruned.safetensors",
      "strength_model": 0.45,
      "model": ["146", 0]
    },
    "class_type": "LoraLoaderModelOnly"
  },
  "149": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "150": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "151": {
    "inputs": { "model": ["153", 0], "head_chunks": 4 },
    "class_type": "MiniMaxLowVRAMAttention"
  },
  "152": {
    "inputs": { "model": ["151", 0], "chunks": 2, "seq_threshold": 4096 },
    "class_type": "MiniMaxChunkFeedForward"
  },
  "153": {
    "inputs": {
      "lora_name": "minmanH3\\motion_speed_slider_mmh3_v1.1.safetensors",
      "strength_model": 1.2,
      "model": ["148", 0]
    },
    "class_type": "LoraLoaderModelOnly"
  },
  "156": {
    "inputs": {
      "model": ["152", 0],
      "mode": "fidelity",
      "steps": 10,
      "warmup_mode": "warmup_ratio",
      "warmup_ratio": 0.2,
      "warmup_steps": 2,
      "topk_mode": "topk_ratio",
      "topk_ratio": 0.2,
      "topk_blocks": 228,
      "dense_layers": 1,
      "min_tokens": 12288,
      "strict": false,
      "dense_backend": "inherit",
      "tail_granularity": "query",
      "reblock_layout": "q_reuse_k",
      "sparse_scope": "target-video",
      "producer_chunk": 16384
    },
    "class_type": "MiniMaxH3SparkAttentionSM120"
  },
  "157": {
    "inputs": {
      "model": ["156", 0],
      "shift_video": 12.0,
      "shift_audio": 3.0
    },
    "class_type": "MiniMaxH3SigmaShift"
  },
  "158": {
    "inputs": {
      "model_name": "t8_compat/BUNNY_H3_ActionLogic_Bridge_V1_T8_Compat.safetensors",
      "enabled": true,
      "alpha": 0.12,
      "magnitude_match": "per_token",
      "token_scope": "text_only_preserve_reference",
      "device": "auto",
      "chunk_tokens": 256
    },
    "class_type": "MiniMaxH3SemanticBridgeConfigT8"
  },
  "159": {
    "inputs": {
      "conditioning": ["136", 0],
      "semantic_bridge": ["158", 0]
    },
    "class_type": "MiniMaxH3SemanticBridgeApplyT8"
  },
  "160": {
    "inputs": { "expression": "round(a * 24)", "values.a": ["132", 0] },
    "class_type": "ComfyMathExpression"
  },
  "161": {
    "inputs": { "image": ["122", 0], "batch_index": 0, "length": ["160", 1] },
    "class_type": "ImageFromBatch"
  },
  "162": {
    "inputs": { "audio": ["121", 0], "start_index": 0, "duration": ["132", 0] },
    "class_type": "TrimAudioDuration"
  },
  "201": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "202": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "203": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "204": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "205": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "206": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "207": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" }
}
"####;
}

pub(super) mod audiolock_dialogue {
    pub(crate) const MANIFEST: &str = r####"schema_version: 1
id: wfl_minimax_h3_reference_audiolock_dialogue
name: MiniMax H3 先音后画 · 原生锁音对白（8步）
workflow_version: 1.0.0
recipe_version: 1.0.0
category: video
mode: ref2va
"####;

    pub(crate) const RECIPE: &str = r####"schema_version: 1
id: rcp_minimax_h3_reference_audiolock_dialogue_1_0_0
name: MiniMax H3 先音后画 · 原生锁音对白（8步）
workflow:
  file: workflow_api.json
inputs:
  duration_seconds:
    type: integer
    label: Duration (seconds)
    required: true
    default: 6
    min: 4
    max: 11
    step: 1
  prompt:
    type: textarea
    label: Prompt
    required: true
    default: ""
  reference_images:
    type: images
    label: Reference images (Picture 1–9)
    required: false
    min_items: 0
    max_items: 9
  reference_videos:
    type: videos
    label: Reference videos
    required: false
    min_items: 0
    max_items: 3
  reference_audios:
    type: audios
    label: Locked dialogue / soundtrack audio (Audio 1 required)
    required: true
    min_items: 1
    max_items: 3
  width:
    type: integer
    label: Width
    required: true
    default: 1344
    min: 32
    max: 2048
    step: 32
  height:
    type: integer
    label: Height
    required: true
    default: 768
    min: 32
    max: 2048
    step: 32
  seed:
    type: seed
    label: Seed
    default: random
    min: 0
    max: 1125899906842624
bindings:
  - source: duration_seconds
    target:
      node: "132"
      input: value
  - source: prompt
    target:
      node: "138"
      input: value
  - source: reference_images
    item: 0
    target:
      node: "149"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_0
  - source: reference_images
    item: 1
    target:
      node: "150"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_1
  - source: reference_images
    item: 2
    target:
      node: "201"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_2
  - source: reference_images
    item: 3
    target:
      node: "202"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_3
  - source: reference_images
    item: 4
    target:
      node: "203"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_4
  - source: reference_images
    item: 5
    target:
      node: "204"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_5
  - source: reference_images
    item: 6
    target:
      node: "205"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_6
  - source: reference_images
    item: 7
    target:
      node: "206"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_7
  - source: reference_images
    item: 8
    target:
      node: "207"
      input: image
    clear_targets:
      - node: "136"
        input: ref_images.ref_image_8
  - source: reference_videos
    item: 0
    target:
      node: "40"
      input: file
    clear_targets:
      - node: "136"
        input: ref_videos.ref_video_0
      - node: "136"
        input: ref_video_audios.ref_video_audio_0
  - source: reference_videos
    item: 1
    target:
      node: "42"
      input: file
    clear_targets:
      - node: "136"
        input: ref_videos.ref_video_1
      - node: "136"
        input: ref_video_audios.ref_video_audio_1
  - source: reference_videos
    item: 2
    target:
      node: "44"
      input: file
    clear_targets:
      - node: "136"
        input: ref_videos.ref_video_2
      - node: "136"
        input: ref_video_audios.ref_video_audio_2
  - source: reference_audios
    item: 0
    target:
      node: "50"
      input: audio
  - source: reference_audios
    item: 1
    target:
      node: "51"
      input: audio
    clear_targets:
      - node: "136"
        input: ref_audios.ref_audio_0
  - source: reference_audios
    item: 2
    target:
      node: "52"
      input: audio
    clear_targets:
      - node: "136"
        input: ref_audios.ref_audio_1
  - source: width
    target:
      node: "136"
      input: width
  - source: height
    target:
      node: "136"
      input: height
  - source: seed
    target:
      node: "129"
      input: noise_seed
outputs:
  - id: generated_video
    type: video
    node: "92"
    required: true
"####;

    pub(crate) const WORKFLOW: &str = r####"{
  "40": { "inputs": { "file": "__AI_STUDIO_OPTIONAL__.mp4" }, "class_type": "LoadVideo" },
  "41": { "inputs": { "video": ["40", 0] }, "class_type": "GetVideoComponents" },
  "42": { "inputs": { "file": "__AI_STUDIO_OPTIONAL__.mp4" }, "class_type": "LoadVideo" },
  "43": { "inputs": { "video": ["42", 0] }, "class_type": "GetVideoComponents" },
  "44": { "inputs": { "file": "__AI_STUDIO_OPTIONAL__.mp4" }, "class_type": "LoadVideo" },
  "45": { "inputs": { "video": ["44", 0] }, "class_type": "GetVideoComponents" },
  "50": { "inputs": { "audio": "__AI_STUDIO_REQUIRED__.wav" }, "class_type": "LoadAudio" },
  "51": { "inputs": { "audio": "__AI_STUDIO_OPTIONAL__.wav" }, "class_type": "LoadAudio" },
  "52": { "inputs": { "audio": "__AI_STUDIO_OPTIONAL__.wav" }, "class_type": "LoadAudio" },
  "92": {
    "inputs": {
      "filename_prefix": "video/MiniMax_H3_AudioLock_Dialogue",
      "format": "auto",
      "format.codec": "auto",
      "codec": "auto",
      "video": ["130", 0]
    },
    "class_type": "SaveVideo"
  },
  "119": {
    "inputs": { "vae_name": "minmaxh3\\minimax_h3_lynnreal_light_vae_int8_convrot.safetensors" },
    "class_type": "VAELoader"
  },
  "120": {
    "inputs": { "vae_name": "minmaxh3\\minimax_h3_audio_vae_fp32.safetensors" },
    "class_type": "VAELoader"
  },
  "122": {
    "inputs": { "samples": ["125", 0], "vae": ["119", 0] },
    "class_type": "VAEDecode"
  },
  "123": {
    "inputs": { "sampler_name": "res_multistep" },
    "class_type": "KSamplerSelect"
  },
  "125": {
    "inputs": {
      "noise": ["129", 0],
      "guider": ["126", 0],
      "sampler": ["123", 0],
      "sigmas": ["147", 0],
      "latent_image": ["170", 1]
    },
    "class_type": "SamplerCustomAdvanced"
  },
  "126": {
    "inputs": {
      "model": ["170", 0],
      "conditioning": ["136", 0]
    },
    "class_type": "BasicGuider"
  },
  "127": {
    "inputs": {
      "unet_name": "minmaxh3\\minimax_h3_hybrid_fl2va_ref2va_b25-49-int8.safetensors",
      "weight_dtype": "default"
    },
    "class_type": "UNETLoader"
  },
  "128": {
    "inputs": {
      "clip_name": "minmaxh3\\qwen3vl_32b_minimax_h3_nvfp4_awq.safetensors",
      "type": "minimax",
      "device": "default"
    },
    "class_type": "CLIPLoader"
  },
  "129": {
    "inputs": { "noise_seed": 0 },
    "class_type": "RandomNoise"
  },
  "130": {
    "inputs": {
      "fps": 24,
      "bit_depth": 8,
      "color_space": "sRGB",
      "chroma_subsampling": "none",
      "codec": "none",
      "images": ["161", 0],
      "audio": ["162", 0]
    },
    "class_type": "CreateVideo"
  },
  "131": {
    "inputs": {
      "expression": "max(5, round(a * 24)) + (5 - (max(5, round(a * 24)) % 17)) % 17",
      "values.a": ["132", 0]
    },
    "class_type": "ComfyMathExpression"
  },
  "132": {
    "inputs": { "value": 6 },
    "class_type": "PrimitiveFloat"
  },
  "136": {
    "inputs": {
      "width": 1344,
      "height": 768,
      "ref_image_size": "match",
      "clip": ["128", 0],
      "prompt": ["138", 0],
      "length": ["131", 1],
      "vae": ["119", 0],
      "audio_vae": ["120", 0],
      "ref_images.ref_image_0": ["149", 0],
      "ref_images.ref_image_1": ["150", 0],
      "ref_images.ref_image_2": ["201", 0],
      "ref_images.ref_image_3": ["202", 0],
      "ref_images.ref_image_4": ["203", 0],
      "ref_images.ref_image_5": ["204", 0],
      "ref_images.ref_image_6": ["205", 0],
      "ref_images.ref_image_7": ["206", 0],
      "ref_images.ref_image_8": ["207", 0],
      "ref_videos.ref_video_0": ["41", 0],
      "ref_video_audios.ref_video_audio_0": ["41", 1],
      "ref_videos.ref_video_1": ["43", 0],
      "ref_video_audios.ref_video_audio_1": ["43", 1],
      "ref_videos.ref_video_2": ["45", 0],
      "ref_video_audios.ref_video_audio_2": ["45", 1],
      "ref_audios.ref_audio_0": ["51", 0],
      "ref_audios.ref_audio_1": ["52", 0]
    },
    "class_type": "MiniMaxH3ReferenceToVideo"
  },
  "138": {
    "inputs": { "value": "" },
    "class_type": "PrimitiveStringMultiline"
  },
  "145": {
    "inputs": {
      "lora_name": "minmanH3\\pika_h3_flex_turbo_8step_hd_ref2va.safetensors",
      "strength_model": 1.0,
      "model": ["127", 0]
    },
    "class_type": "LoraLoaderModelOnly"
  },
  "147": {
    "inputs": {
      "scheduler": "simple",
      "steps": 8,
      "denoise": 1,
      "model": ["170", 0]
    },
    "class_type": "BasicScheduler"
  },
  "149": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "150": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "151": {
    "inputs": { "model": ["145", 0], "head_chunks": 4 },
    "class_type": "MiniMaxLowVRAMAttention"
  },
  "152": {
    "inputs": { "model": ["151", 0], "chunks": 2, "seq_threshold": 4096 },
    "class_type": "MiniMaxChunkFeedForward"
  },
  "156": {
    "inputs": {
      "model": ["152", 0],
      "mode": "fidelity",
      "steps": 8,
      "warmup_mode": "warmup_ratio",
      "warmup_ratio": 0.25,
      "warmup_steps": 2,
      "topk_mode": "topk_ratio",
      "topk_ratio": 0.2,
      "topk_blocks": 228,
      "dense_layers": 1,
      "min_tokens": 12288,
      "strict": false,
      "dense_backend": "inherit",
      "tail_granularity": "query",
      "reblock_layout": "q_reuse_k",
      "sparse_scope": "target-video",
      "producer_chunk": 16384
    },
    "class_type": "MiniMaxH3SparkAttentionSM120"
  },
  "157": {
    "inputs": {
      "model": ["156", 0],
      "shift_video": 12.0,
      "shift_audio": 3.0
    },
    "class_type": "MiniMaxH3SigmaShift"
  },
  "160": {
    "inputs": { "expression": "round(a * 24)", "values.a": ["132", 0] },
    "class_type": "ComfyMathExpression"
  },
  "161": {
    "inputs": { "image": ["122", 0], "batch_index": 0, "length": ["160", 1] },
    "class_type": "ImageFromBatch"
  },
  "162": {
    "inputs": { "audio": ["170", 2], "start_index": 0, "duration": ["132", 0] },
    "class_type": "TrimAudioDuration"
  },
  "170": {
    "inputs": {
      "model": ["157", 0],
      "av_latent": ["136", 1],
      "audio_vae": ["120", 0],
      "audio": ["50", 0]
    },
    "class_type": "MiniMaxH3NativeAudioLock"
  },
  "201": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "202": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "203": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "204": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "205": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "206": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" },
  "207": { "inputs": { "image": "__AI_STUDIO_OPTIONAL__.png" }, "class_type": "LoadImage" }
}
"####;
}

pub(super) mod first_last_selflift {
    pub(crate) const MANIFEST: &str = r####"schema_version: 1
id: wfl_minimax_h3_fl2va_first_last_selflift
name: MiniMax H3 首尾帧精控 · SelfLift 高清（10步）
workflow_version: 1.0.0
recipe_version: 1.0.0
category: video
mode: fl2va
"####;

    pub(crate) const RECIPE: &str = r####"schema_version: 1
id: rcp_minimax_h3_fl2va_first_last_selflift_1_0_0
name: MiniMax H3 首尾帧精控 · SelfLift 高清（10步）
workflow:
  file: workflow_api.json
inputs:
  duration_seconds:
    type: integer
    label: Duration (seconds)
    required: true
    default: 6
    min: 4
    max: 11
    step: 1
  prompt:
    type: textarea
    label: Prompt
    required: true
    default: ""
  first_frame:
    type: image
    label: First frame
    required: true
  last_frame:
    type: image
    label: Last frame
    required: true
  width:
    type: integer
    label: Width
    required: true
    default: 1344
    min: 32
    max: 2048
    step: 32
  height:
    type: integer
    label: Height
    required: true
    default: 768
    min: 32
    max: 2048
    step: 32
  seed:
    type: seed
    label: Seed
    default: random
    min: 0
    max: 1125899906842624
bindings:
  - source: duration_seconds
    target:
      node: "132"
      input: value
  - source: prompt
    target:
      node: "138"
      input: value
  - source: first_frame
    target:
      node: "24"
      input: image
  - source: last_frame
    target:
      node: "28"
      input: image
  - source: width
    target:
      node: "14"
      input: width
  - source: height
    target:
      node: "14"
      input: height
  - source: seed
    target:
      node: "125"
      input: seed
outputs:
  - id: generated_video
    type: video
    node: "92"
    required: true
"####;

    pub(crate) const WORKFLOW: &str = r####"{
  "14": {
    "inputs": {
      "prompt": ["138", 0],
      "width": 1344,
      "height": 768,
      "length": ["131", 1],
      "clip": ["128", 0],
      "vae": ["119", 0],
      "first_frame": ["24", 0]
    },
    "class_type": "MiniMaxH3ImageToVideo"
  },
  "24": {
    "inputs": { "image": "__AI_STUDIO_REQUIRED__.png" },
    "class_type": "LoadImage"
  },
  "28": {
    "inputs": { "image": "__AI_STUDIO_REQUIRED__.png" },
    "class_type": "LoadImage"
  },
  "63": {
    "inputs": { "expression": "a - 1", "values.a": ["160", 1] },
    "class_type": "ComfyMathExpression"
  },
  "64": {
    "inputs": {
      "positive": ["14", 0],
      "latent": ["14", 1],
      "vae": ["119", 0],
      "image": ["28", 0],
      "frame_idx": ["63", 1]
    },
    "class_type": "MiniMaxH3AddGuide"
  },
  "92": {
    "inputs": {
      "filename_prefix": "video/MiniMax_H3_FL2VA_SelfLift",
      "format": "auto",
      "format.codec": "auto",
      "codec": "auto",
      "video": ["130", 0]
    },
    "class_type": "SaveVideo"
  },
  "119": {
    "inputs": { "vae_name": "minmaxh3\\minimax_h3_lynnreal_light_vae_int8_convrot.safetensors" },
    "class_type": "VAELoader"
  },
  "120": {
    "inputs": { "vae_name": "minmaxh3\\minimax_h3_audio_vae_fp32.safetensors" },
    "class_type": "VAELoader"
  },
  "121": {
    "inputs": { "samples": ["125", 0], "vae": ["120", 0] },
    "class_type": "VAEDecodeAudio"
  },
  "122": {
    "inputs": { "samples": ["125", 0], "vae": ["119", 0] },
    "class_type": "VAEDecode"
  },
  "123": {
    "inputs": { "sampler_name": "euler" },
    "class_type": "KSamplerSelect"
  },
  "125": {
    "inputs": {
      "model": ["157", 0],
      "positive": ["64", 0],
      "negative": ["139", 0],
      "vae": ["119", 0],
      "latent_image": ["14", 1],
      "sampler": ["123", 0],
      "sigmas": ["147", 0],
      "seed": 0,
      "cfg": 1.0,
      "transition_step": 6,
      "lowres_scale": 0.55,
      "rho": 0.0,
      "w_min": 0.5,
      "w_max": 1.0,
      "upscaler_model": "minmaxh3\\minimax_h3_latent_upscaler_3d_conv_v1_fp16.safetensors",
      "highres_tiling": false,
      "upscaler_unload": true
    },
    "class_type": "SelfLiftH3Sampler"
  },
  "127": {
    "inputs": {
      "unet_name": "minmaxh3\\minimax_h3_hybrid_fl2va_ref2va_b25-49-int8.safetensors",
      "weight_dtype": "default"
    },
    "class_type": "UNETLoader"
  },
  "128": {
    "inputs": {
      "clip_name": "minmaxh3\\qwen3vl_32b_minimax_h3_nvfp4_awq.safetensors",
      "type": "minimax",
      "device": "default"
    },
    "class_type": "CLIPLoader"
  },
  "130": {
    "inputs": {
      "fps": 24,
      "bit_depth": 8,
      "color_space": "sRGB",
      "chroma_subsampling": "none",
      "codec": "none",
      "images": ["161", 0],
      "audio": ["162", 0]
    },
    "class_type": "CreateVideo"
  },
  "131": {
    "inputs": {
      "expression": "max(5, round(a * 24)) + (5 - (max(5, round(a * 24)) % 17)) % 17",
      "values.a": ["132", 0]
    },
    "class_type": "ComfyMathExpression"
  },
  "132": {
    "inputs": { "value": 6 },
    "class_type": "PrimitiveFloat"
  },
  "138": {
    "inputs": { "value": "" },
    "class_type": "PrimitiveStringMultiline"
  },
  "139": {
    "inputs": { "conditioning": ["64", 0] },
    "class_type": "ConditioningZeroOut"
  },
  "145": {
    "inputs": {
      "lora_name": "minmanH3\\minimax_h3_dmad_full_dareties_v4_step600_comfy_fro.safetensors",
      "strength_model": 0.8,
      "model": ["127", 0]
    },
    "class_type": "LoraLoaderModelOnly"
  },
  "146": {
    "inputs": {
      "lora_name": "minmanH3\\Motion_Repair_V2.safetensors",
      "strength_model": 0.25,
      "model": ["145", 0]
    },
    "class_type": "LoraLoaderModelOnly"
  },
  "147": {
    "inputs": {
      "scheduler": "simple",
      "steps": 10,
      "denoise": 1,
      "model": ["157", 0]
    },
    "class_type": "BasicScheduler"
  },
  "151": {
    "inputs": { "model": ["146", 0], "head_chunks": 4 },
    "class_type": "MiniMaxLowVRAMAttention"
  },
  "152": {
    "inputs": { "model": ["151", 0], "chunks": 2, "seq_threshold": 4096 },
    "class_type": "MiniMaxChunkFeedForward"
  },
  "156": {
    "inputs": {
      "model": ["152", 0],
      "mode": "fidelity",
      "steps": 10,
      "warmup_mode": "warmup_ratio",
      "warmup_ratio": 0.2,
      "warmup_steps": 2,
      "topk_mode": "topk_ratio",
      "topk_ratio": 0.2,
      "topk_blocks": 228,
      "dense_layers": 1,
      "min_tokens": 12288,
      "strict": false,
      "dense_backend": "inherit",
      "tail_granularity": "query",
      "reblock_layout": "q_reuse_k",
      "sparse_scope": "target-video",
      "producer_chunk": 16384
    },
    "class_type": "MiniMaxH3SparkAttentionSM120"
  },
  "157": {
    "inputs": {
      "model": ["156", 0],
      "shift_video": 12.0,
      "shift_audio": 3.0
    },
    "class_type": "MiniMaxH3SigmaShift"
  },
  "160": {
    "inputs": { "expression": "round(a * 24)", "values.a": ["132", 0] },
    "class_type": "ComfyMathExpression"
  },
  "161": {
    "inputs": { "image": ["122", 0], "batch_index": 0, "length": ["160", 1] },
    "class_type": "ImageFromBatch"
  },
  "162": {
    "inputs": { "audio": ["121", 0], "start_index": 0, "duration": ["132", 0] },
    "class_type": "TrimAudioDuration"
  }
}
"####;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::product::h3_resolution::{compile_checked, presets_for};
    use crate::application::shot_workflow_compatibility::{
        classify_shot_recipe, ShotVideoInputMode,
    };
    use crate::application::workflow_manifest::WorkflowManifest;
    use crate::compiler::{
        BindingValidator, FinalCompiledWorkflowValidator, RecipeParser, WorkflowCompiler,
        WorkflowValidator,
    };
    use crate::domain::{CompileRequest, InputValue, SeedValue, ShotStage, WorkflowDocument};
    use serde_json::{json, Value};
    use std::collections::BTreeMap;

    fn compile_ref(
        recipe_yaml: &str,
        workflow_json: &str,
        dims: Option<(i64, i64, i64)>,
        refs: (usize, usize, usize),
    ) -> Result<Value, crate::compiler::CompileError> {
        let recipe = RecipeParser::parse(recipe_yaml).unwrap();
        let workflow =
            WorkflowDocument::parse(serde_json::from_str(workflow_json).unwrap()).unwrap();
        WorkflowValidator::validate(&workflow).unwrap();
        BindingValidator::validate(&recipe, &workflow).unwrap();
        let mut values = BTreeMap::from([
            (
                "prompt".into(),
                InputValue::String("Use <Picture 1> as the subject.".into()),
            ),
            ("seed".into(), InputValue::Seed(SeedValue::Fixed(42))),
            (
                "reference_images".into(),
                InputValue::Images((0..refs.0).map(|i| format!("ref-{i}.png")).collect()),
            ),
            (
                "reference_videos".into(),
                InputValue::Videos((0..refs.1).map(|i| format!("ref-{i}.mp4")).collect()),
            ),
            (
                "reference_audios".into(),
                InputValue::Audios((0..refs.2).map(|i| format!("ref-{i}.wav")).collect()),
            ),
        ]);
        if let Some((w, h, dur)) = dims {
            values.insert("width".into(), InputValue::Integer(w));
            values.insert("height".into(), InputValue::Integer(h));
            values.insert("duration_seconds".into(), InputValue::Integer(dur));
        }
        let result = compile_checked(
            &WorkflowCompiler,
            &workflow,
            &recipe,
            &CompileRequest::new(values),
        )?;
        FinalCompiledWorkflowValidator::validate(&result.workflow, &recipe, &[]).unwrap();
        Ok(result.workflow)
    }

    #[test]
    fn flagship_selflift_cinema_validates_and_compiles_cleanly() {
        let manifest = WorkflowManifest::parse(selflift_cinema::MANIFEST).unwrap();
        manifest.validate().unwrap();
        let recipe = RecipeParser::parse(selflift_cinema::RECIPE).unwrap();
        let compat = classify_shot_recipe(ShotStage::Video, &manifest.id, &recipe).unwrap();
        assert_eq!(compat.input_mode, ShotVideoInputMode::ReferenceMedia);
        assert!(!presets_for(
            serde_json::from_str(selflift_cinema::WORKFLOW).unwrap(),
            &recipe
        )
        .is_empty());

        let g = compile_ref(
            selflift_cinema::RECIPE,
            selflift_cinema::WORKFLOW,
            Some((1504, 832, 8)),
            (3, 0, 0),
        )
        .unwrap();
        assert_eq!(g["125"]["class_type"], "SelfLiftH3Sampler");
        assert_eq!(g["125"]["inputs"]["seed"], 42);
        assert_eq!(g["123"]["inputs"]["sampler_name"], "euler");
        assert_eq!(g["136"]["inputs"]["width"], 1504);
        assert_eq!(g["136"]["inputs"]["height"], 832);
        assert_eq!(g["132"]["inputs"]["value"], 8);
        assert_eq!(g["156"]["class_type"], "MiniMaxH3SparkAttentionSM120");
        assert!(g.get("202").is_none());
        assert!(g.get("40").is_none());
        assert!(g.get("50").is_none());
        assert!(compile_ref(
            selflift_cinema::RECIPE,
            selflift_cinema::WORKFLOW,
            None,
            (0, 0, 0)
        )
        .is_err());
    }

    #[test]
    fn flagship_action_apex_wires_semantic_bridge_and_action_loras() {
        let manifest = WorkflowManifest::parse(action_apex::MANIFEST).unwrap();
        manifest.validate().unwrap();
        let recipe = RecipeParser::parse(action_apex::RECIPE).unwrap();
        let compat = classify_shot_recipe(ShotStage::Video, &manifest.id, &recipe).unwrap();
        assert_eq!(compat.input_mode, ShotVideoInputMode::ReferenceMedia);

        let g = compile_ref(
            action_apex::RECIPE,
            action_apex::WORKFLOW,
            Some((1344, 768, 6)),
            (2, 0, 0),
        )
        .unwrap();
        assert_eq!(g["158"]["class_type"], "MiniMaxH3SemanticBridgeConfigT8");
        assert_eq!(g["159"]["class_type"], "MiniMaxH3SemanticBridgeApplyT8");
        assert_eq!(g["125"]["inputs"]["positive"], json!(["159", 0]));
        assert_eq!(g["146"]["inputs"]["strength_model"], 0.35);
        assert_eq!(g["148"]["inputs"]["strength_model"], 0.45);
        assert_eq!(g["153"]["inputs"]["strength_model"], 1.2);
        assert_eq!(g["158"]["inputs"]["alpha"], 0.12);
    }

    #[test]
    fn flagship_audiolock_dialogue_locks_primary_audio_and_requires_audio() {
        let manifest = WorkflowManifest::parse(audiolock_dialogue::MANIFEST).unwrap();
        manifest.validate().unwrap();
        let recipe = RecipeParser::parse(audiolock_dialogue::RECIPE).unwrap();
        let compat = classify_shot_recipe(ShotStage::Video, &manifest.id, &recipe).unwrap();
        assert_eq!(compat.input_mode, ShotVideoInputMode::ReferenceMedia);

        assert!(compile_ref(
            audiolock_dialogue::RECIPE,
            audiolock_dialogue::WORKFLOW,
            None,
            (2, 0, 0)
        )
        .is_err());
        let g = compile_ref(
            audiolock_dialogue::RECIPE,
            audiolock_dialogue::WORKFLOW,
            Some((1344, 768, 7)),
            (2, 0, 1),
        )
        .unwrap();
        assert_eq!(g["170"]["class_type"], "MiniMaxH3NativeAudioLock");
        assert_eq!(g["50"]["inputs"]["audio"], "ref-0.wav");
        assert_eq!(g["162"]["inputs"]["audio"], json!(["170", 2]));
        assert!(g.get("51").is_none());
        assert!(g.get("52").is_none());
        assert!(g["136"]["inputs"].get("ref_audios.ref_audio_0").is_none());
    }

    #[test]
    fn flagship_first_last_selflift_compiles_as_first_last_mode() {
        let manifest = WorkflowManifest::parse(first_last_selflift::MANIFEST).unwrap();
        manifest.validate().unwrap();
        let recipe = RecipeParser::parse(first_last_selflift::RECIPE).unwrap();
        let compat = classify_shot_recipe(ShotStage::Video, &manifest.id, &recipe).unwrap();
        assert_eq!(compat.input_mode, ShotVideoInputMode::FirstLast);
        let workflow =
            WorkflowDocument::parse(serde_json::from_str(first_last_selflift::WORKFLOW).unwrap())
                .unwrap();
        WorkflowValidator::validate(&workflow).unwrap();
        BindingValidator::validate(&recipe, &workflow).unwrap();
        let values = BTreeMap::from([
            (
                "prompt".into(),
                InputValue::String("Smooth cinematic transition.".into()),
            ),
            ("first_frame".into(), InputValue::Image("first.png".into())),
            ("last_frame".into(), InputValue::Image("last.png".into())),
            ("width".into(), InputValue::Integer(1344)),
            ("height".into(), InputValue::Integer(768)),
            ("duration_seconds".into(), InputValue::Integer(6)),
            ("seed".into(), InputValue::Seed(SeedValue::Fixed(77))),
        ]);
        let compiled = compile_checked(
            &WorkflowCompiler,
            &workflow,
            &recipe,
            &CompileRequest::new(values),
        )
        .unwrap();
        FinalCompiledWorkflowValidator::validate(&compiled.workflow, &recipe, &[]).unwrap();
        assert_eq!(compiled.workflow["125"]["class_type"], "SelfLiftH3Sampler");
        assert_eq!(compiled.workflow["64"]["class_type"], "MiniMaxH3AddGuide");
        assert_eq!(compiled.workflow["24"]["inputs"]["image"], "first.png");
        assert_eq!(compiled.workflow["28"]["inputs"]["image"], "last.png");
    }
}
