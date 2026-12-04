use serde::Serialize;

pub(super) const AUDIO_FILENAME: &str = "music.ogg";
pub(super) const MUSIC_PATH: &str = "music";

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct SongManifest<'a> {
    #[serde(rename = "ID")]
    pub id: &'a str,
    pub audio: &'a str,
    pub title: &'a str,
    pub artist: &'a str,
    pub list_artist: &'a str,
    pub lyricist: &'a str,
    pub composer: &'a str,
    pub arranger: &'a str,
    pub icon: &'a str,
    pub levels: Vec<SongLevel<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct SongLevel<'a> {
    pub editor: &'a str,
    pub difficulty: u8,
    pub path: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Level<'a> {
    pub version: u8,
    pub music_info_name: &'a str,
    pub level: u8,
    pub music_path: &'a str,
    pub score_offset: f64,
    pub init_bpm: BpmEvent,
    pub init_time_signature: TimeSignature,
    pub bpm_change_events: Vec<BpmEvent>,
    pub time_signature: Vec<TimeSignature>,
    pub phase_change_events: [(); 0],
    pub single_notes: Vec<SingleNote>,
    pub hold_notes: Vec<HoldNote>,
    pub shift_notes: [(); 0],
    pub rush_notes: [(); 0],
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct BpmEvent {
    pub tick: i64,
    pub bpm: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct TimeSignature {
    pub tick: i64,
    pub numerator: u32,
    pub denominator: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct SingleNote {
    pub tick: i64,
    pub lane: u8,
    #[serde(rename = "Type")]
    pub kind: u8,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct HoldNote {
    pub tick: i64,
    pub lane: u8,
    #[serde(rename = "Type")]
    pub kind: u8,
    pub duration: i64,
}
