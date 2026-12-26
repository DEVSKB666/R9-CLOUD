use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WaveformSummary {
    pub peaks: String,
    pub frames: u64,
    pub rate: u32,
    pub lanes: u8,
    pub version: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    pub id: String,
    #[serde(default)]
    pub pack_product: String,
    #[serde(default)]
    pub folder_path: String,
    pub name: String,
    pub filename: String,
    pub pack: String,
    #[serde(default)]
    pub pack_id: String,
    #[serde(default)]
    pub pack_series_id: String,
    #[serde(default)]
    pub pack_series_name: String,
    #[serde(default)]
    pub cover_asset_id: Option<String>,
    #[serde(default)]
    pub category_ids: Vec<String>,
    pub instrument: String,
    pub genre: String,
    /// The pack's genre(s) when the owner or the server's lookup set one; then it
    /// is the sound's genre for filtering, ahead of words in the file name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pack_genre: String,
    pub kind: String,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub duration: f64,
    pub sample_rate: u32,
    pub channels: u16,
    pub bytes: u64,
    pub tags: Vec<String>,
    pub waveform: Vec<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waveform_envelope: Option<String>,
    #[serde(default, rename = "waveformV3", skip_serializing_if = "Option::is_none")]
    pub waveform_v3: Option<WaveformSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waveform_duration: Option<f64>,
    pub features: Vec<f32>,
    pub favorite: bool,
    pub source: String,
    pub local_available: bool,
    pub ready: bool,
    pub color: String,
    pub cloud_state: String,
    #[serde(default = "default_analysis_state")]
    pub analysis_state: String,
    pub created_at: i64,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SearchQuery {
    pub text: String,
    pub pack: Option<String>,
    pub hide_demo: bool,
    pub instrument: Option<String>,
    pub genre: Option<String>,
    /// A genre typed into the search box ("house", "dnb"): matches sounds of that
    /// genre, and sounds whose name, pack or tags carry the typed words, so a
    /// sound with a missing or wrong genre is still found.
    pub text_genre: Option<String>,
    /// The words typed for `text_genre`, as written ("dnb").
    pub text_genre_phrase: Option<String>,
    pub kind: Option<String>,
    pub key: Option<String>,
    pub bpm_min: Option<f64>,
    pub key_root: Option<String>,
    pub key_mode: Option<String>,
    pub tag: Option<String>,
    /// Sound types that must match (Splice "+") and must not match ("−").
    pub types: Vec<String>,
    pub exclude_types: Vec<String>,
    pub folder_path: Option<String>,
    pub downloaded: bool,
    pub bpm_max: Option<f64>,
    /// Fit a project (see `project_match`): its tempo, how many BPM away a sound
    /// may be, whether half and double time count, and its key ("F minor").
    pub match_bpm: Option<f64>,
    pub match_range: Option<f64>,
    pub match_half_double: bool,
    pub match_key: Option<String>,
    pub favorites: bool,
    pub collection_id: Option<String>,
    /// Only these sounds (a featured collection from the server), at most 200.
    pub ids: Vec<String>,
    pub category_id: Option<String>,
    pub sort: Option<String>,
    pub limit: Option<u32>,
    pub offset: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub samples: Vec<Sample>,
    pub total: u64,
}

/// How many sounds of a pack a search finds.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackCount {
    pub id: String,
    pub count: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryStats {
    pub samples: u64,
    pub favorites: u64,
    pub packs: u64,
    pub total_bytes: u64,
    pub vault_bytes: u64,
    pub cache_bytes: u64,
    pub staging_bytes: u64,
    pub free_bytes: u64,
    pub vault_path: String,
    pub demo_samples: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SamplePatch {
    pub name: Option<String>,
    pub pack: Option<String>,
    pub instrument: Option<String>,
    pub genre: Option<String>,
    pub kind: Option<String>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub tags: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    pub id: String,
    pub name: String,
    pub count: u64,
    pub color: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RenderSpec {
    pub tempo: Option<f64>,
    pub semitones: f32,
    pub gain: f32,
    pub reverse: bool,
}
impl Default for RenderSpec {
    fn default() -> Self {
        Self {
            tempo: None,
            semitones: 0.0,
            gain: 1.0,
            reverse: false,
        }
    }
}
impl RenderSpec {
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.tempo
                .is_none_or(|v| v.is_finite() && (20.0..=400.0).contains(&v)),
            "Tempo must be between 20 and 400 BPM"
        );
        anyhow::ensure!(
            self.semitones.is_finite() && (-24.0..=24.0).contains(&self.semitones),
            "Pitch must be between -24 and 24 semitones"
        );
        anyhow::ensure!(
            self.gain.is_finite() && (0.0..=2.0).contains(&self.gain),
            "Gain must be between 0 and 2"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedSample {
    pub sample_id: String,
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
    pub duration: f64,
    pub spec: RenderSpec,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportProgress {
    pub running: bool,
    pub scanned: u64,
    pub imported: u64,
    pub skipped: u64,
    pub failed: u64,
    pub current: String,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportRoot {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StackTrack {
    pub sample_id: String,
    pub volume: f32,
    pub muted: bool,
    pub solo: bool,
    pub semitones: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Stack {
    pub name: String,
    pub tempo: f64,
    pub key: String,
    pub bars: u32,
    pub tracks: Vec<StackTrack>,
}
impl Default for Stack {
    fn default() -> Self {
        Self {
            name: "Untitled stack".into(),
            tempo: 120.0,
            key: "C minor".into(),
            bars: 4,
            tracks: vec![],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub reduce_motion: bool,
    pub reduce_transparency: bool,
    pub language: String,
    pub theme: String,
    pub density: String,
    /// Layout of the sample library: list, compact, gallery or folder.
    pub sample_view: String,
    pub text_scale: u32,
    pub autoplay: bool,
    pub keyboard_shortcuts: bool,
    pub show_demo_sounds: bool,
    pub api_url: String,
    pub supabase_url: String,
    pub supabase_anon_key: String,
    #[serde(default)]
    pub vps_auth_issuer: String,
    pub drive_client_id: String,
    pub drive_client_secret: String,
    pub cache_limit_gb: u32,
    pub min_free_gb: u32,
    pub auto_prepare: bool,
    pub analysis_paused: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            reduce_motion: false,
            reduce_transparency: false,
            language: "th".into(),
            theme: "dark".into(),
            density: "comfortable".into(),
            sample_view: "list".into(),
            text_scale: 100,
            autoplay: false,
            keyboard_shortcuts: true,
            show_demo_sounds: true,
            api_url: option_env!("R9_API_URL")
                .or(option_env!("SAMPLEVAULT_API_URL"))
                .unwrap_or("http://127.0.0.1:8787")
                .into(),
            supabase_url: String::new(),
            supabase_anon_key: String::new(),
            vps_auth_issuer: String::new(),
            drive_client_id: String::new(),
            drive_client_secret: String::new(),
            cache_limit_gb: 4,
            min_free_gb: 2,
            auto_prepare: true,
            analysis_paused: false,
        }
    }
}

fn default_analysis_state() -> String {
    "ready".into()
}
