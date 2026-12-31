export type AspectMode = "fit" | "zoom" | "stretch";

export type AssOverrideMode = "no" | "scale" | "force";

export interface SubtitleStyle {
  font_size: number;
  bold: boolean;
  text_color: string;
  background_color: string;
  outline_color: string;
  outline_width: number;
  bottom_offset: number;
  strip_sdh: boolean;
  ass_override: AssOverrideMode;
}

export const DEFAULT_SUBTITLE_STYLE: SubtitleStyle = {
  font_size: 22,
  bold: false,
  text_color: "#FFFFFFFF",
  background_color: "#00000000",
  outline_color: "#FF000000",
  outline_width: 2.0,
  bottom_offset: 10,
  strip_sdh: false,
  ass_override: "no",
};

export type TrackKind = "video" | "audio" | "subtitle";

export interface MediaTrack {
  id: number;
  kind: TrackKind;
  title: string | null;
  language: string | null;
  selected: boolean;
}

export interface ChapterMarker {
  title: string;
  time_sec: number;
}

export interface VideoAdjustments {
  brightness: number;
  contrast: number;
  saturation: number;
  gamma: number;
  deinterlace: boolean;
}

export const DEFAULT_VIDEO_ADJUSTMENTS: VideoAdjustments = {
  brightness: 0,
  contrast: 0,
  saturation: 0,
  gamma: 0,
  deinterlace: false,
};

export interface PlaybackStats {
  video_codec: string | null;
  width: number;
  height: number;
  fps: number;
  dropped_frames: number;
  vo: string | null;
  hwdec: string | null;
  audio_codec: string | null;
  audio_channels: string | null;
  video_bitrate_kbps: number | null;
  cache_total_mib: number;
  cache_duration_sec: number;
}

export interface PlayerSnapshot {
  position_sec: number;
  duration_sec: number;
  buffered_sec: number;
  paused: boolean;
  volume: number;
  muted: boolean;
  speed: number;
  aspect_mode: AspectMode;
  subtitle_delay_sec: number;
  audio_delay_sec?: number;
  night_mode?: boolean;
  dialogue_boost?: boolean;
  video_adjustments?: VideoAdjustments;
  stats?: PlaybackStats | null;
  audio_tracks: MediaTrack[];
  subtitle_tracks: MediaTrack[];
  active_audio_id: number | null;
  active_sub_id: number | null;
  active_secondary_sub_id?: number | null;
  chapters?: ChapterMarker[];
  eof_reached: boolean;
  error: string | null;
}

export interface PlayerErrorPayload {
  code: string;
  message: string;
  detail: string;
  dll_search_paths: string[];
}

export interface PlayerInitStatus {
  initialized: boolean;
  snapshot: PlayerSnapshot;
}

export type PlayerCommand =
  | {
      type: "load_url";
      url: string;
      headers?: Record<string, string> | null;
      video_size_bytes?: number | null;
    }
  | { type: "toggle_pause" }
  | { type: "seek_absolute"; position_sec: number }
  | { type: "seek_relative"; delta_sec: number }
  | { type: "set_volume"; volume: number }
  | { type: "toggle_mute" }
  | { type: "set_speed"; speed: number }
  | { type: "set_aspect_mode"; mode: AspectMode }
  | { type: "select_audio_track"; track_id: number | null }
  | { type: "select_subtitle_track"; track_id: number | null }
  | { type: "select_secondary_subtitle_track"; track_id: number | null }
  | {
      type: "add_external_subtitle";
      url: string;
      title: string | null;
      language: string | null;
    }
  | { type: "set_subtitle_delay"; delay_sec: number }
  | { type: "set_audio_delay"; delay_sec: number }
  | { type: "set_audio_enhancement"; night_mode: boolean; dialogue_boost: boolean }
  | { type: "set_video_adjustments"; adjustments: VideoAdjustments }
  | { type: "apply_subtitle_style"; style: SubtitleStyle }
  | { type: "set_video_disabled"; disabled: boolean }
  | { type: "stop" };
