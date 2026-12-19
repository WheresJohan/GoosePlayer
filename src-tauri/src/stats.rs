use serde::Serialize;
use serde_json::Value;

/// Everything the media-info overlay and the live readout need.
#[derive(Serialize, Default, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LiveStats {
    pub path: Option<String>,
    pub filename: Option<String>,
    pub media_title: Option<String>,
    pub file_format: Option<String>,
    pub file_size: Option<i64>,
    pub video_codec: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub video_bitrate: Option<f64>,
    pub audio_codec: Option<String>,
    pub audio_bitrate: Option<f64>,
    pub audio_channels: Option<i64>,
    pub audio_sample_rate: Option<f64>,
    pub container_fps: Option<f64>,
    pub estimated_fps: Option<f64>,
    pub display_fps: Option<f64>,
    pub hwdec_current: Option<String>,
    pub current_vo: Option<String>,
    pub current_gpu_context: Option<String>,
    pub video_primaries: Option<String>,
    pub video_gamma: Option<String>,
    pub video_peak: Option<f64>,
    pub target_primaries: Option<String>,
    pub target_gamma: Option<String>,
    pub target_peak: Option<f64>,
    pub frame_drops: Option<i64>,
    pub decoder_drops: Option<i64>,
    pub mistimed_drops: Option<i64>,
    pub vo_delayed: Option<i64>,
    pub demuxer: Option<String>,
    pub duration: Option<f64>,
    pub time_pos: Option<f64>,
    pub paused: Option<bool>,
    pub eof: Option<bool>,
    pub crop_w: Option<i64>,
    pub crop_h: Option<i64>,
    pub crop_x: Option<i64>,
    pub crop_y: Option<i64>,
}

pub trait StatsProvider {
    fn get(&self, name: &str, format: &str) -> Option<Value>;
}

pub fn number(value: Option<Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse::<f64>().ok(),
        _ => None,
    }
}

pub fn integer(value: Option<Value>) -> Option<i64> {
    match value? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.parse::<i64>().ok(),
        _ => None,
    }
}

pub fn text(value: Option<Value>) -> Option<String> {
    match value? {
        Value::String(s) if !s.is_empty() && s != "no" => Some(s),
        _ => None,
    }
}

pub fn flag(value: Option<Value>) -> Option<bool> {
    match value? {
        Value::Bool(b) => Some(b),
        Value::String(s) => match s.as_str() {
            "yes" | "true" => Some(true),
            "no" | "false" => Some(false),
            _ => None,
        },
        Value::Number(n) => n.as_i64().map(|v| v != 0),
        _ => None,
    }
}

pub fn build<P: StatsProvider>(provider: &P) -> LiveStats {
    let text_prop = |name: &str| text(provider.get(name, "string"));
    let int_prop = |name: &str| integer(provider.get(name, "int64"));
    let num_prop = |name: &str| number(provider.get(name, "double"));
    let flag_prop = |name: &str| flag(provider.get(name, "flag"));
    // Filter metadata is text: mpv refuses `int64` on it, and the key carries
    // the filter's own name, not a slash-separated path.
    let crop_prop = |name: &str| integer(provider.get(name, "string"));

    LiveStats {
        path: text_prop("path"),
        filename: text_prop("filename"),
        media_title: text_prop("media-title"),
        file_format: text_prop("file-format"),
        file_size: int_prop("file-size"),
        video_codec: text_prop("video-codec"),
        width: int_prop("width"),
        height: int_prop("height"),
        video_bitrate: num_prop("video-bitrate"),
        audio_codec: text_prop("audio-codec"),
        audio_bitrate: num_prop("audio-bitrate"),
        audio_channels: int_prop("audio-params/channel-count"),
        audio_sample_rate: num_prop("audio-params/samplerate"),
        container_fps: num_prop("container-fps"),
        estimated_fps: num_prop("estimated-vf-fps"),
        display_fps: num_prop("display-fps"),
        hwdec_current: text_prop("hwdec-current"),
        current_vo: text_prop("current-vo"),
        current_gpu_context: text_prop("current-gpu-context"),
        video_primaries: text_prop("video-params/primaries"),
        video_gamma: text_prop("video-params/gamma"),
        video_peak: num_prop("video-params/max-luma"),
        target_primaries: text_prop("video-target-params/primaries"),
        target_gamma: text_prop("video-target-params/gamma"),
        target_peak: num_prop("video-target-params/max-luma"),
        frame_drops: int_prop("frame-drop-count"),
        decoder_drops: int_prop("decoder-frame-drop-count"),
        mistimed_drops: int_prop("mistimed-frame-count"),
        vo_delayed: int_prop("vo-delayed-frame-count"),
        demuxer: text_prop("demuxer"),
        duration: num_prop("duration"),
        time_pos: num_prop("time-pos"),
        paused: flag_prop("pause"),
        eof: flag_prop("eof-reached"),
        crop_w: crop_prop("vf-metadata/gpcrop/by-key/lavfi.bbox.w"),
        crop_h: crop_prop("vf-metadata/gpcrop/by-key/lavfi.bbox.h"),
        crop_x: crop_prop("vf-metadata/gpcrop/by-key/lavfi.bbox.x1"),
        crop_y: crop_prop("vf-metadata/gpcrop/by-key/lavfi.bbox.y1"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Fake(HashMap<String, Value>);

    impl StatsProvider for Fake {
        fn get(&self, name: &str, _format: &str) -> Option<Value> {
            self.0.get(name).cloned()
        }
    }

    fn fake(pairs: &[(&str, Value)]) -> Fake {
        Fake(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        )
    }

    #[test]
    fn reads_the_usual_properties() {
        let provider = fake(&[
            ("video-codec", Value::String("hevc (Main 10)".into())),
            ("width", Value::from(3840)),
            ("height", Value::from(2160)),
            ("hwdec-current", Value::String("d3d11va".into())),
            ("current-vo", Value::String("gpu-next".into())),
            ("current-gpu-context", Value::String("d3d11".into())),
            ("video-params/primaries", Value::String("bt.2020".into())),
            ("video-params/gamma", Value::String("pq".into())),
            ("video-target-params/primaries", Value::String("bt.709".into())),
            ("pause", Value::Bool(false)),
        ]);
        let stats = build(&provider);
        assert_eq!(stats.video_codec.as_deref(), Some("hevc (Main 10)"));
        assert_eq!(stats.width, Some(3840));
        assert_eq!(stats.hwdec_current.as_deref(), Some("d3d11va"));
        assert_eq!(stats.video_primaries.as_deref(), Some("bt.2020"));
        assert_eq!(stats.target_primaries.as_deref(), Some("bt.709"));
        assert_eq!(stats.paused, Some(false));
    }

    #[test]
    fn null_and_missing_values_stay_null_never_zero() {
        let provider = fake(&[
            ("mistimed-frame-count", Value::Null),
            ("frame-drop-count", Value::from(2)),
            ("hwdec-current", Value::String("no".into())),
        ]);
        let stats = build(&provider);
        assert_eq!(stats.mistimed_drops, None);
        assert_eq!(stats.frame_drops, Some(2));
        assert_eq!(stats.hwdec_current, None, "\"no\" means there is no hw decoder");
        let json = serde_json::to_value(&stats).unwrap();
        assert!(json["mistimedDrops"].is_null());
    }

    #[test]
    fn numbers_given_as_strings_still_read() {
        let provider = fake(&[
            ("duration", Value::String("95.5".into())),
            ("width", Value::String("1920".into())),
            ("pause", Value::String("yes".into())),
        ]);
        let stats = build(&provider);
        assert_eq!(stats.duration, Some(95.5));
        assert_eq!(stats.width, Some(1920));
        assert_eq!(stats.paused, Some(true));
    }

    #[test]
    fn crop_fields_are_read_as_text_from_the_labelled_bbox_filter() {
        // Values copied from the probe of the project's own libmpv on
        // Letterbox 239.mp4: bbox writes its box as frame metadata, as text.
        let provider = fake(&[
            ("vf-metadata/gpcrop/by-key/lavfi.bbox.w", Value::String("1280".into())),
            ("vf-metadata/gpcrop/by-key/lavfi.bbox.h", Value::String("536".into())),
            ("vf-metadata/gpcrop/by-key/lavfi.bbox.x1", Value::String("0".into())),
            ("vf-metadata/gpcrop/by-key/lavfi.bbox.y1", Value::String("92".into())),
        ]);
        let stats = build(&provider);
        assert_eq!(
            (stats.crop_w, stats.crop_h, stats.crop_x, stats.crop_y),
            (Some(1280), Some(536), Some(0), Some(92))
        );
    }

    #[test]
    fn crop_fields_stay_empty_when_the_filter_is_not_running() {
        let provider = fake(&[]);
        let stats = build(&provider);
        assert_eq!(
            (stats.crop_w, stats.crop_h, stats.crop_x, stats.crop_y),
            (None, None, None, None)
        );
    }
}
