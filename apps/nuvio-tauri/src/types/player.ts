export type AspectMode = "fit" | "zoom" | "stretch";

export type TrackKind = "video" | "audio" | "subtitle";

export interface MediaTrack {
  id: number;
  kind: TrackKind;
  title: string | null;
  language: string | null;
  selected: boolean;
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
  audio_tracks: MediaTrack[];
  subtitle_tracks: MediaTrack[];
  active_audio_id: number | null;
  active_sub_id: number | null;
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
  | { type: "load_url"; url: string }
  | { type: "toggle_pause" }
  | { type: "seek_absolute"; position_sec: number }
  | { type: "seek_relative"; delta_sec: number }
  | { type: "set_volume"; volume: number }
  | { type: "toggle_mute" }
  | { type: "set_speed"; speed: number }
  | { type: "set_aspect_mode"; mode: AspectMode }
  | { type: "select_audio_track"; track_id: number | null }
  | { type: "select_subtitle_track"; track_id: number | null }
  | {
      type: "add_external_subtitle";
      url: string;
      title: string | null;
      language: string | null;
    }
  | { type: "stop" };
