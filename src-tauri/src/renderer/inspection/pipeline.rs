use crate::core::editing::{ProcessVersion, WhiteBalanceInspection};

/// Active processing and display settings.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelineInspection {
    pub process_version: ProcessVersion,
    pub development_source: String,
    pub display_intent: String,
    pub base_exposure_ev: Option<f32>,
    pub user_exposure_ev: f32,
    /// Gains uploaded to the camera stage after resolving the recipe.
    pub camera_white_balance: Option<[f32; 3]>,
    pub white_balance: Option<WhiteBalanceInspection>,
}

impl Default for PipelineInspection {
    fn default() -> Self {
        Self {
            process_version: ProcessVersion::default(),
            development_source: "-".to_string(),
            display_intent: "-".to_string(),
            base_exposure_ev: None,
            user_exposure_ev: 0.0,
            camera_white_balance: None,
            white_balance: None,
        }
    }
}
