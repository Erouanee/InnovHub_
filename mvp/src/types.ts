// Miroir des structures sérialisées par src-tauri/src/pipeline.rs.

export type Phase = "idle" | "recording" | "processing";

export interface StateEvent {
  phase: Phase;
  message: string | null;
}

export interface Timings {
  capture_stop_ms: number;
  preprocess_ms: number;
  transcription_ms: number;
  format_ms: number;
  llm_ms: number;
  total_ms: number;
  inject_ms: number;
}

// src-tauri/src/fidelity.rs
export type IssueKind =
  | "number_missing"
  | "number_added"
  | "unit_missing"
  | "unit_added"
  | "negation_changed"
  | "name_missing"
  | "name_added"
  | "length_drift";

export interface Issue {
  kind: IssueKind;
  detail: string;
}

export interface FidelityReport {
  ok: boolean;
  issues: Issue[];
}

// src-tauri/src/inject.rs
export type InjectionOutcome =
  | { status: "pasted" }
  // Repli : le collage était demandé et a échoué.
  | { status: "clipboard"; reason: string }
  // « Écrire au curseur » décoché : le presse-papiers est voulu.
  | { status: "clipboard_only" }
  | { status: "disabled" };

export interface DictationResult {
  text: string;
  raw_text: string;
  cleaned_text: string;
  word_count: number;
  audio_secs: number;
  voiced_secs: number;
  timings: Timings;
  profile: string;
  reformatted: boolean;
  fidelity: FidelityReport | null;
  injection: InjectionOutcome;
  notice: string | null;
}

export type ModelStatus =
  | { status: "loading" }
  | { status: "ready"; load_ms: number }
  | { status: "missing"; path: string }
  | { status: "failed"; message: string };

export interface Formatting {
  spoken_punctuation: boolean;
  fillers: boolean;
  auto_format: boolean;
  french_spacing: boolean;
  capitalize: boolean;
  lexicon: boolean;
}

// Réglages modifiables sans redémarrer.
export interface LiveOptions {
  shortcut: string;
  profile: string;
  injection_enabled: boolean;
  use_llm: boolean;
  formatting: Formatting;
}

// Modification partielle : seules les clés présentes sont appliquées.
export type OptionsPatch = Partial<
  Pick<LiveOptions, "profile" | "injection_enabled" | "use_llm"> & Formatting
>;

export interface ProfileInfo {
  id: string;
  label: string;
}

export interface Settings {
  shortcut: string;
  mode: "push_to_talk" | "toggle";
  whisper_model: string;
  language: string;
  llm: { command: string };
}

export interface StatusSnapshot {
  phase: Phase;
  model: ModelStatus;
  settings: Settings;
  options: LiveOptions;
  profiles: ProfileInfo[];
  accessibility: boolean;
  last_result: DictationResult | null;
  last_error: string | null;
}

export const EVT_STATE = "dictation-state";
export const EVT_RESULT = "dictation-result";
