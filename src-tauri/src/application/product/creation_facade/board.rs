//! Atomic visual board creation. Does not submit a Task, WorkflowRun, or batch.
use super::*;
use crate::{
    application::{
        generation_input_preparer::GenerationInputValue,
        ports::{RepositoryError, ShotStageConfigRecord, ShotVideoInputAsset, ShotVideoInputScope},
        prompt_library_service::canonical_prompt_text,
        shot_service::validate_stage_config_values,
        shot_video_input_service::ShotVideoInputService,
        shot_workflow_compatibility::{classify_shot_recipe, ShotVideoInputMode},
    },
    compiler::RecipeParser,
    domain::{canonical_shot_name, validate_project_id, ShotStage},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use uuid::Uuid;

const MAX_ROWS: usize = 500;
const BOARD_VERSION: u8 = 1;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BoardCommit {
    pub project_id: String,
    pub operation_id: String,
    pub selection_ref: String,
    pub rows: Vec<BoardRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BoardRow {
    pub name: String,
    pub prompt: String,
    pub values: BTreeMap<String, BoardScalarValue>,
    pub inputs: Vec<ShotVideoInputAsset>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum BoardScalarValue {
    Integer { value: i64 },
    Number { value: f64 },
    SeedRandom,
    SeedFixed { value: String },
}

impl BoardScalarValue {
    fn into_input(self) -> Option<GenerationInputValue> {
        use crate::domain::SeedValue;
        Some(match self {
            Self::Integer { value } => GenerationInputValue::Integer(value),
            Self::Number { value } if value.is_finite() => GenerationInputValue::Number(value),
            Self::Number { .. } => return None,
            Self::SeedRandom => GenerationInputValue::Seed(SeedValue::Random),
            Self::SeedFixed { value } => {
                GenerationInputValue::Seed(SeedValue::Fixed(value.parse::<u64>().ok()?))
            }
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BoardReceipt {
    pub version: u8,
    pub project_id: String,
    pub operation_id: String,
    pub shot_ids: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardReceiptPage {
    pub items: Vec<BoardReceipt>,
    pub next_cursor: Option<String>,
}

pub struct PreparedBoardRow {
    pub config: ShotStageConfigRecord,
    pub name: String,
    pub prompt: String,
    pub inputs: Vec<ShotVideoInputAsset>,
}

pub struct PreparedBoard {
    pub project_id: String,
    pub operation_id: String,
    pub request_hash: String,
    pub selection: ExactGeneratorSelection,
    pub workflow_sha256: String,
    pub recipe_sha256: String,
    pub assets: BTreeMap<String, (String, String)>,
    pub rows: Vec<PreparedBoardRow>,
}

#[derive(Debug)]
pub enum BoardWriteError {
    Repository(RepositoryError),
    Conflict,
    StaleGenerator,
    Row(usize, &'static str),
}

impl From<RepositoryError> for BoardWriteError {
    fn from(error: RepositoryError) -> Self {
        Self::Repository(error)
    }
}
fn write_error(error: BoardWriteError) -> ProductError {
    match error {
        BoardWriteError::Repository(error) => ProductError::internal(error),
        BoardWriteError::Conflict => ProductError::new(
            "BOARD_OPERATION_CONFLICT",
            "这个操作编号已用于其他请求，请先核对原回执。",
            Some("REVIEW_RUN"),
        ),
        BoardWriteError::StaleGenerator => ProductError::new(
            "STALE_PREVIEW",
            "生成器已失效或版本变化，请重选后重新校验。",
            Some("EDIT_INPUT"),
        ),
        BoardWriteError::Row(row, reason) => row_error(row, reason),
    }
}
fn row_error(index: usize, reason: &'static str) -> ProductError {
    let mut error = ProductError::new(
        "BOARD_ROW_INVALID",
        "本次没有创建任何镜头，已导入素材保留。",
        Some("EDIT_INPUT"),
    );
    error.details.input_row = Some(index);
    error.details.input_reason = Some(reason);
    error
}

#[async_trait::async_trait]
pub trait BoardRepository: Send + Sync {
    async fn lookup(
        &self,
        project_id: &str,
        operation_id: &str,
        expected_hash: Option<&str>,
    ) -> Result<Option<BoardReceipt>, BoardWriteError>;
    async fn close_uncommitted(
        &self,
        project_id: &str,
        operation_id: &str,
    ) -> Result<Option<BoardReceipt>, BoardWriteError>;
    async fn commit(&self, board: &PreparedBoard) -> Result<BoardReceipt, BoardWriteError>;
    async fn recent(
        &self,
        project_id: &str,
        before: Option<&str>,
        limit: u32,
    ) -> Result<BoardReceiptPage, BoardWriteError>;
}

fn check_project(project_id: &str) -> Result<(), ProductError> {
    validate_project_id(project_id)
        .map_err(|_| ProductError::new("INVALID_INPUT", "项目标识无效。", None))
}

fn check_operation(operation_id: &str) -> Result<(), ProductError> {
    if !operation_id
        .strip_prefix("bdo_")
        .is_some_and(|id| Uuid::parse_str(id).is_ok())
    {
        return Err(ProductError::new(
            "INVALID_INPUT",
            "看板操作编号无效。",
            None,
        ));
    }
    Ok(())
}

pub async fn get_board_receipt(
    repository: &dyn BoardRepository,
    project_id: &str,
    operation_id: &str,
) -> Result<Option<BoardReceipt>, ProductError> {
    check_project(project_id)?;
    check_operation(operation_id)?;
    repository
        .lookup(project_id, operation_id, None)
        .await
        .map_err(write_error)
}

pub async fn close_uncommitted_board(
    repository: &dyn BoardRepository,
    project_id: &str,
    operation_id: &str,
) -> Result<Option<BoardReceipt>, ProductError> {
    check_project(project_id)?;
    check_operation(operation_id)?;
    repository
        .close_uncommitted(project_id, operation_id)
        .await
        .map_err(write_error)
}

pub async fn list_board_receipts(
    repository: &dyn BoardRepository,
    project_id: &str,
    cursor: Option<&str>,
    limit: Option<u32>,
) -> Result<BoardReceiptPage, ProductError> {
    check_project(project_id)?;
    if let Some(cursor) = cursor {
        check_operation(cursor)?;
    }
    repository
        .recent(project_id, cursor, limit.unwrap_or(20).clamp(1, 100))
        .await
        .map_err(write_error)
}

impl ProductCreationFacade {
    pub async fn board_commit(
        &self,
        repository: &dyn BoardRepository,
        video: &ShotVideoInputService,
        mut incoming: BoardCommit,
    ) -> Result<BoardReceipt, ProductError> {
        check_project(&incoming.project_id)?;
        check_operation(&incoming.operation_id)?;
        if incoming.rows.is_empty() || incoming.rows.len() > MAX_ROWS {
            return Err(ProductError::new(
                "INVALID_INPUT",
                "一次需要提交 1–500 行；超出请先拆分看板。",
                Some("EDIT_INPUT"),
            ));
        }
        let selection = ExactGeneratorSelection::decode(&incoming.selection_ref)?;
        for (index, row) in incoming.rows.iter_mut().enumerate() {
            row.name =
                canonical_shot_name(&row.name).map_err(|_| row_error(index + 1, "镜头名称无效"))?;
            row.prompt = canonical_prompt_text(&row.prompt)
                .map_err(|_| row_error(index + 1, "提示词无效或过长"))?;
            row.inputs.sort_by(|a, b| {
                a.input_key
                    .cmp(&b.input_key)
                    .then_with(|| a.ordinal.cmp(&b.ordinal))
            });
            if row.prompt.is_empty() || row.inputs.len() > 12 {
                return Err(row_error(
                    index + 1,
                    "提示词不能为空，引用素材总数不能超过 12",
                ));
            }
        }
        let bytes = serde_json::to_vec(&(
            BOARD_VERSION,
            "board",
            &incoming.project_id,
            &incoming.selection_ref,
            &incoming.rows,
        ))
        .map_err(ProductError::internal)?;
        let request_hash = format!("{:x}", Sha256::digest(&bytes));
        if let Some(receipt) = repository
            .lookup(
                &incoming.project_id,
                &incoming.operation_id,
                Some(&request_hash),
            )
            .await
            .map_err(write_error)?
        {
            return Ok(receipt);
        }
        self.bindings
            .get(&incoming.project_id)
            .await
            .map_err(ProductError::binding)?;
        let scope = ShotVideoInputScope {
            project_id: incoming.project_id.clone(),
            shot_id: String::new(),
            workflow_version_id: selection.workflow_version_id.clone(),
            recipe_id: selection.recipe_id.clone(),
        };
        let def = video
            .active_video_definition(&scope)
            .await
            .map_err(|_| ProductError::invalid_selection())?;
        let recipe =
            RecipeParser::parse(&def.recipe_yaml).map_err(|_| ProductError::invalid_selection())?;
        let compatibility = classify_shot_recipe(ShotStage::Video, &def.workflow_id, &recipe)
            .map_err(|_| ProductError::invalid_selection())?;
        let mut names = HashSet::new();
        let assets = video
            .exact_asset_facts(
                &incoming.project_id,
                incoming
                    .rows
                    .iter()
                    .flat_map(|row| row.inputs.iter().map(|slot| slot.asset_id.clone()))
                    .collect(),
            )
            .await
            .map_err(|_| {
                ProductError::new(
                    "INVALID_INPUT",
                    "无法核对项目内的输入素材。",
                    Some("EDIT_INPUT"),
                )
            })?;

        let mut rows = Vec::new();
        let stamp = chrono::Utc::now();
        for (index, row) in incoming.rows.into_iter().enumerate() {
            if !names.insert(row.name.to_lowercase()) {
                return Err(row_error(index + 1, "所选行含有重名镜头"));
            }
            let has = |key| row.inputs.iter().any(|input| input.input_key == key);
            match compatibility.input_mode {
                ShotVideoInputMode::SingleImage { .. } if !has("first_frame") => {
                    return Err(row_error(index + 1, "单图视频需要首帧"))
                }
                ShotVideoInputMode::FirstLast if !has("first_frame") || !has("last_frame") => {
                    return Err(row_error(index + 1, "需同时提供首帧和尾帧"))
                }
                _ => {}
            }
            video
                .validate_media_for_definition(&scope, &def, &row.inputs)
                .await
                .map_err(|_| row_error(index + 1, "输入素材不安全、已失效或不适用此生成器"))?;
            if row
                .inputs
                .iter()
                .any(|slot| !assets.contains_key(&slot.asset_id))
            {
                return Err(row_error(index + 1, "有素材已删除或不属于此项目"));
            }
            let values = row
                .values
                .into_iter()
                .map(|(key, value)| {
                    value
                        .into_input()
                        .map(|value| (key, value))
                        .ok_or_else(|| row_error(index + 1, "标量或随机种子的格式无效"))
                })
                .collect::<Result<BTreeMap<_, _>, _>>()?;
            let scalar_values = validate_stage_config_values(ShotStage::Video, &def, &values)
                .map_err(|_| row_error(index + 1, "时长、分辨率或其他参数不在此生成器允许范围"))?;
            let config = ShotStageConfigRecord {
                shot_id: format!("sht_{}", Uuid::new_v4()),
                stage: ShotStage::Video,
                workflow_version_id: selection.workflow_version_id.clone(),
                recipe_id: selection.recipe_id.clone(),
                scalar_values,
                updated_at: stamp,
            };
            rows.push(PreparedBoardRow {
                config,
                name: row.name,
                prompt: row.prompt,
                inputs: row.inputs,
            });
        }
        let prepared = PreparedBoard {
            project_id: incoming.project_id,
            operation_id: incoming.operation_id,
            request_hash,
            selection,
            workflow_sha256: def.workflow_sha256,
            recipe_sha256: def.recipe_sha256,
            assets,
            rows,
        };
        repository.commit(&prepared).await.map_err(write_error)
    }
}
