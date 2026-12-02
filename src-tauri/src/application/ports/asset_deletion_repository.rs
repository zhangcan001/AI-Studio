use super::RepositoryError;
use crate::domain::{AssetId, TaskId};
use async_trait::async_trait;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssetDeletionReferences {
    pub asset_id: AssetId,
    pub active_production_item_ids: Vec<String>,
    pub active_task_ids: Vec<TaskId>,
    pub historical_task_ids: Vec<TaskId>,
    /// Immutable execution inputs, independent of Task status.
    pub snapshot_input_task_ids: Vec<TaskId>,
    /// Terminal source outputs are warnings, not immutable input blockers.
    pub historical_source_task_ids: Vec<TaskId>,
    pub historical_production_output_ids: Vec<String>,
    pub historical_review_ids: Vec<String>,
    /// Actual audit facts must survive schema-038 cascade deletion.
    pub meaningful_artifact_review_ids: Vec<String>,
    /// Automatic pending rows contain no human review fact.
    pub placeholder_artifact_review_ids: Vec<String>,
    /// Immutable provenance edges that point at one of this asset's versions.
    /// These are hard blockers: removing the asset would destroy lineage.
    pub generation_asset_version_ids: Vec<String>,
    /// Live semantic relations.  These are kept as IDs so the repository
    /// port remains independent from UI wording while the application layer
    /// can produce concrete, readable blocker messages.
    pub reference_set_ids: Vec<String>,
    pub reference_anchor_ids: Vec<String>,
    pub shot_reference_ids: Vec<String>,
    pub story_entity_cover_names: Vec<String>,
    pub story_entity_image_names: Vec<String>,
    pub shot_video_input_ids: Vec<String>,
    pub selected_by_shot_ids: Vec<String>,
    pub selected_image_by_shot_ids: Vec<String>,
    pub selected_video_by_shot_ids: Vec<String>,
}

#[async_trait]
pub trait AssetDeletionRepository: Send + Sync {
    async fn references_for(
        &self,
        project_id: &str,
        asset_ids: &[AssetId],
    ) -> Result<Vec<AssetDeletionReferences>, RepositoryError>;
}

/// Shared application policy, including whitespace-only comments. Unknown states fail closed.
pub fn artifact_review_is_placeholder(decision: &str, revision: i64, comment: &str) -> bool {
    decision == "PENDING" && revision == 0 && comment.trim().is_empty()
}

impl AssetDeletionReferences {
    pub fn blocking_reasons(&self) -> Vec<String> {
        let mut blocking_reasons = Vec::new();
        if !self.meaningful_artifact_review_ids.is_empty() {
            blocking_reasons.push("该素材已经形成审核记录。当前数据库结构中删除素材会同时删除审核历史，因此为保护审计记录，暂不允许删除该素材。".to_owned());
        }
        if !self.snapshot_input_task_ids.is_empty() {
            blocking_reasons.push("该素材已作为历史生成任务的固定输入保存。删除会破坏该任务的输入复现与精确重试，请保留该素材。".to_owned());
        }
        if !self.active_production_item_ids.is_empty() {
            blocking_reasons.push(
                "该素材正在被生产队列使用，请等待任务完成或取消对应批次后再删除。".to_owned(),
            );
        }
        if !self.active_task_ids.is_empty() {
            blocking_reasons
                .push("该素材正被活动任务使用，请等待任务完成或取消后再删除。".to_owned());
        }
        if !self.generation_asset_version_ids.is_empty() {
            push_unique_reason(
                &mut blocking_reasons,
                format!(
                    "该素材的资产版本仍被生成溯源记录“{}”使用，请先移除溯源关系。",
                    self.generation_asset_version_ids.join("、")
                ),
            );
        }
        for reference_anchor_id in &self.reference_anchor_ids {
            push_unique_reason(
                &mut blocking_reasons,
                format!(
                    "该素材仍被旧版参考锚点“{reference_anchor_id}”使用，请先解除 Anchor 关系。"
                ),
            );
        }
        for name in &self.story_entity_cover_names {
            push_unique_reason(
                &mut blocking_reasons,
                format!("该素材仍被故事实体“{name}”用作封面，请先更换或移除实体封面。"),
            );
        }
        for name in &self.story_entity_image_names {
            push_unique_reason(
                &mut blocking_reasons,
                format!("该素材仍被故事实体“{name}”用作参考图片，请先从实体中移除该图片。"),
            );
        }
        for shot_id in &self.shot_reference_ids {
            push_unique_reason(
                &mut blocking_reasons,
                format!("该素材仍被镜头“{shot_id}”的旧版 Shot Reference 使用，请先解除镜头引用。"),
            );
        }
        for shot_id in &self.shot_video_input_ids {
            push_unique_reason(
                &mut blocking_reasons,
                format!("该素材仍被镜头“{shot_id}”的正式视频输入使用，请先解除输入绑定。"),
            );
        }
        for shot_id in &self.selected_image_by_shot_ids {
            push_unique_reason(
                &mut blocking_reasons,
                format!("该素材仍被镜头“{shot_id}”选为图片关键帧，请先更换 selected image asset。"),
            );
        }
        for shot_id in &self.selected_video_by_shot_ids {
            push_unique_reason(
                &mut blocking_reasons,
                format!("该素材仍被镜头“{shot_id}”选为视频关键帧，请先更换 selected video asset。"),
            );
        }
        for shot_id in &self.selected_by_shot_ids {
            if !self.selected_image_by_shot_ids.contains(shot_id)
                && !self.selected_video_by_shot_ids.contains(shot_id)
            {
                push_unique_reason(
                    &mut blocking_reasons,
                    format!("该素材仍被镜头“{shot_id}”选为关键帧，请先更换选中的素材。"),
                );
            }
        }
        blocking_reasons
    }
}

fn push_unique_reason(reasons: &mut Vec<String>, reason: String) {
    if !reasons.contains(&reason) {
        reasons.push(reason);
    }
}
