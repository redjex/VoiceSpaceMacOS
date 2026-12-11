import { invoke } from "@tauri-apps/api/core";

export interface Settings {
  light: boolean;
  accent: number;
  tone: number;
  text: number;
  animations: boolean;
  language: "ru" | "en";
  speakers: boolean;
  hotkey: string;
  autoInsert: boolean;
  microphone: string;
}

export interface ModelStatus { ready: boolean; totalBytes: number; remainingBytes: number; directory: string }
export interface Permissions { macos: boolean; microphone: "notDetermined" | "granted" | "denied"; accessibility: boolean }
export interface ModelsEvent { state: "running" | "done" | "error" | "cancelled"; completed: number; total: number; file: string; error: string | null; status: ModelStatus | null }

export interface SessionInfo { state: "idle" | "recording" | "processing"; mode: "chat" | "dictation" | ""; speakers: boolean; fromHotkey: boolean; error: string | null }
export interface Segment { startMs: number; endMs: number; speaker: string; text: string }
export interface Transcript { segments: Segment[]; speakers: number; speakerFailed: boolean }
export interface Level { level: number; elapsedMs: number }

export interface Entry {
  id: string;
  title: string;
  kind: "chat" | "dictation" | "import";
  status: "completed" | "no_speech" | "speaker_error" | "saved" | "processing";
  createdAt: number;
  durationMs: number;
  speakerCount: number;
  segments: Segment[];
}
export interface Done { entry: Entry | null; mode: string; text: string; pasted: boolean }

export interface Job {
  id: string;
  title: string;
  stage: "waiting" | "decoding" | "recognizing" | "speakers" | "done" | "error" | "cancelled";
  percent: number;
  transcript: Transcript | null;
  entry: Entry | null;
  error: string | null;
}

export interface User { id: string; name: string; provider: string; avatarUrl: string | null }
export type AuthState =
  | { status: "signedOut" }
  | { status: "waiting" }
  | { status: "signedIn"; user: User; offline: boolean };

export interface Bootstrap { settings: Settings; models: ModelStatus; session: SessionInfo; version: string; hotkeyError: string | null }

export const api = {
  bootstrap: () => invoke<Bootstrap>("bootstrap"),
  setSettings: (settings: Settings) => invoke<void>("settings_set", { settings }),
  hotkeyCapture: (active: boolean) => invoke<void>("hotkey_capture", { active }),
  microphones: () => invoke<string[]>("microphones"),
  privacySettings: (kind: "microphone" | "accessibility") => invoke<void>("privacy_settings", { kind }),
  permissionsStatus: () => invoke<Permissions>("permissions_status"),
  modelsDownload: () => invoke<void>("models_download"),
  modelsImport: (folder: string) => invoke<void>("models_import", { folder }),
  modelsCancel: () => invoke<void>("models_cancel"),
  authBegin: (provider: "google" | "telegram") => invoke<void>("auth_begin", { provider }),
  authRestore: () => invoke<AuthState>("auth_restore"),
  authLogout: () => invoke<void>("auth_logout"),
  avatar: (url: string) => invoke<string>("avatar", { url }),
  recordings: () => invoke<Entry[]>("recordings_list"),
  deleteRecording: (id: string) => invoke<void>("recordings_delete", { id }),
  renameRecording: (id: string, title: string) => invoke<void>("recordings_rename", { id, title }),
  recordingAudio: (id: string) => invoke<string>("recordings_audio", { id }),
  exportText: (path: string, contents: string) => invoke<void>("export_text", { path, contents }),
  copyText: (contents: string) => invoke<void>("copy_text", { contents }),
  sessionStart: (mode: "chat" | "dictation", speakers: boolean) => invoke<void>("session_start", { mode, speakers }),
  sessionStop: () => invoke<void>("session_stop"),
  sessionCancel: () => invoke<void>("session_cancel"),
  importStart: (path: string, speakers: boolean) => invoke<string>("import_start", { path, speakers }),
  retranscribe: (id: string, speakers: boolean) => invoke<void>("retranscribe", { id, speakers }),
  jobCancel: (id: string) => invoke<void>("job_cancel", { id }),
};
