import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  EVT_RESULT,
  EVT_STATE,
  type DictationResult,
  type FidelityReport,
  type InjectionOutcome,
  type IssueKind,
  type LiveOptions,
  type ModelStatus,
  type OptionsPatch,
  type StateEvent,
  type StatusSnapshot,
} from "./types";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

const badge = $<HTMLSpanElement>("model-badge");
const modelHelp = $<HTMLElement>("model-help");
const accessibilityHelp = $<HTMLElement>("accessibility-help");
const errorBox = $<HTMLElement>("error");
const text = $<HTMLTextAreaElement>("text");
// Le sélecteur de version est un contrôle segmenté : trois boutons radio
// dans un conteneur, plutôt qu'un menu local.
const viewGroup = $<HTMLElement>("view");
const viewValue = () =>
  viewGroup.querySelector<HTMLInputElement>("input:checked")?.value ?? "text";
const copy = $<HTMLButtonElement>("copy");
const statusLine = $<HTMLParagraphElement>("status-line");
const fidelityBox = $<HTMLElement>("fidelity");
const fidelityIssues = $<HTMLUListElement>("fidelity-issues");
const profileSelect = $<HTMLSelectElement>("profile");
const llmRow = $<HTMLElement>("llm-row");
const llmHelp = $<HTMLElement>("llm-help");
const meta = $<HTMLParagraphElement>("meta");
const panel = $<HTMLElement>("settings");
const panelOpen = $<HTMLButtonElement>("settings-open");
const shortcutBtn = $<HTMLButtonElement>("shortcut");
const shortcutError = $<HTMLParagraphElement>("shortcut-error");
const timingsSummary = $<HTMLElement>("timings-summary");
const timingsPanel = $<HTMLElement>("timings-panel");
const timingsOpen = $<HTMLButtonElement>("timings-open");

// La fenêtre est cachée, pas détruite : on garde la dernière dictée pour
// pouvoir basculer entre texte final, texte nettoyé et transcription brute
// sans redemander quoi que ce soit au cœur de l'app.
let last: DictationResult | null = null;

// Historique de la session, du plus récent au plus ancien. Le cœur de l'app ne
// garde que la dernière dictée : la liste vit ici, en mémoire, et disparaît
// avec l'app — rien n'est écrit sur disque.
type Entry = { id: number; at: Date; result: DictationResult };
const HISTORY_MAX = 200;
const history: Entry[] = [];
let nextId = 1;
let selectedId: number | null = null;
const historyList = $<HTMLOListElement>("history-list");
const historyEmpty = $<HTMLElement>("history-empty");
const historyCount = $<HTMLElement>("history-count");
// Commande du sidecar de reformulation, relue à chaque instantané : elle décide
// si la case « Reformuler » a un sens.
let llmCommand = "";
// Raccourci en vigueur, pour pouvoir le réafficher si une capture est annulée.
let shortcut = "";
let capturing = false;

function renderModel(model: ModelStatus) {
  const labels: Record<ModelStatus["status"], string> = {
    loading: "Chargement du modèle…",
    ready: "Prêt",
    missing: "Modèle absent",
    failed: "Erreur modèle",
  };
  badge.textContent = labels[model.status];
  badge.dataset.status = model.status;
  modelHelp.hidden = model.status !== "missing";
  if (model.status === "missing") $("model-path").textContent = model.path;
  if (model.status === "failed") renderError(model.message);
}

function renderError(message: string | null) {
  errorBox.hidden = !message;
  errorBox.textContent = message ?? "";
}

function injectionLabel(injection: InjectionOutcome): string {
  switch (injection.status) {
    case "pasted":
      return "Écrit au curseur.";
    case "clipboard":
      return `Dans le presse-papiers (Cmd+V). ${injection.reason}`;
    case "clipboard_only":
      return "Dans le presse-papiers (Cmd+V).";
    case "disabled":
      return "Collage au curseur désactivé : le texte est ci-dessus.";
  }
}

const ISSUE_LABELS: Record<IssueKind, string> = {
  number_missing: "chiffre perdu",
  number_added: "chiffre ajouté",
  unit_missing: "unité perdue",
  unit_added: "unité ajoutée",
  negation_changed: "négation modifiée",
  name_missing: "nom propre perdu",
  name_added: "nom propre ajouté",
  length_drift: "longueur très différente",
};

function renderFidelity(report: FidelityReport | null, reformatted: boolean) {
  // On n'alerte que sur un rejet : un rapport valide n'a rien à dire.
  const rejected = report !== null && !report.ok && !reformatted;
  fidelityBox.hidden = !rejected;
  fidelityIssues.replaceChildren();
  if (!rejected) return;
  for (const issue of report.issues) {
    const li = document.createElement("li");
    li.textContent = `${ISSUE_LABELS[issue.kind]} — ${issue.detail}`;
    fidelityIssues.append(li);
  }
}

function renderResult(result: DictationResult) {
  last = result;
  const bodies = { text: result.text, cleaned: result.cleaned_text, raw: result.raw_text };
  text.value = bodies[viewValue() as keyof typeof bodies] ?? result.text;
  copy.disabled = false;

  for (const dd of document.querySelectorAll<HTMLElement>("#timings dd")) {
    const key = dd.dataset.k as keyof DictationResult["timings"];
    dd.textContent = `${result.timings[key]} ms`;
  }
  // Le détail vit dans un panneau ; l'infobulle du chronomètre donne le total
  // au survol, sans rien ouvrir.
  const seconds = (result.timings.total_ms / 1000).toFixed(2).replace(".", ",");
  const summary = `${seconds} s · ${result.word_count} mots`;
  timingsSummary.textContent = summary;
  timingsOpen.title = `Latence : ${summary}`;

  const steps = [injectionLabel(result.injection)];
  if (result.reformatted) steps.push("Reformulé et vérifié.");
  if (result.notice) steps.push(result.notice);
  statusLine.textContent = steps.join(" ");

  renderFidelity(result.fidelity, result.reformatted);
  meta.textContent =
    `${result.word_count} mots · profil ${result.profile} · ${result.audio_secs.toFixed(1)} s ` +
    `enregistrées dont ${result.voiced_secs.toFixed(1)} s de parole`;
}

// Deux instantanés successifs renvoient le même objet sérialisé : on reconnaît
// une dictée déjà vue à son contenu et à ses mesures.
const sameResult = (a: DictationResult, b: DictationResult) =>
  a.text === b.text &&
  a.raw_text === b.raw_text &&
  a.audio_secs === b.audio_secs &&
  a.timings.total_ms === b.timings.total_ms;

const clock = new Intl.DateTimeFormat("fr-FR", { hour: "2-digit", minute: "2-digit" });

function renderHistory() {
  historyCount.textContent = String(history.length);
  historyEmpty.hidden = history.length > 0;
  historyList.replaceChildren(
    ...history.map((entry) => {
      const li = document.createElement("li");
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "history-item";
      btn.setAttribute("aria-current", String(entry.id === selectedId));

      const meta = document.createElement("span");
      meta.className = "history-meta";
      const time = document.createElement("time");
      time.dateTime = entry.at.toISOString();
      time.textContent = clock.format(entry.at);
      const detail = document.createElement("span");
      detail.textContent = `${entry.result.profile} · ${entry.result.word_count} mots`;
      meta.append(time, detail);

      const preview = document.createElement("span");
      preview.className = "history-text";
      preview.textContent = entry.result.text.trim() || "(dictée vide)";

      btn.append(meta, preview);
      btn.addEventListener("click", () => select(entry));
      li.append(btn);
      return li;
    }),
  );
}

function select(entry: Entry) {
  selectedId = entry.id;
  renderResult(entry.result);
  renderHistory();
}

// Ajoute une dictée en tête et l'affiche, sauf si c'est la même que la
// précédente (instantané relu au retour de la fenêtre).
function record(result: DictationResult) {
  if (history.length && sameResult(history[0].result, result)) return;
  const entry = { id: nextId++, at: new Date(), result };
  history.unshift(entry);
  history.length = Math.min(history.length, HISTORY_MAX);
  select(entry);
}

// Les modificateurs s'écrivent comme partout sur macOS ; la touche principale
// arrive au format `KeyboardEvent.code`, que le parseur Rust accepte tel quel
// mais qui ne se montre pas à l'utilisateur (« KeyD » plutôt que « D »).
const MOD_SYMBOLS: Record<string, string> = {
  cmd: "⌘",
  command: "⌘",
  super: "⌘",
  cmdorctrl: "⌘",
  cmdorcontrol: "⌘",
  commandorctrl: "⌘",
  commandorcontrol: "⌘",
  ctrl: "⌃",
  control: "⌃",
  alt: "⌥",
  option: "⌥",
  shift: "⇧",
};

const KEY_LABELS: Record<string, string> = {
  Space: "Espace",
  Enter: "⏎",
  Escape: "Échap",
  Tab: "⇥",
  Backspace: "⌫",
  Delete: "⌦",
  ArrowUp: "↑",
  ArrowDown: "↓",
  ArrowLeft: "←",
  ArrowRight: "→",
};

function keyLabel(token: string): string {
  if (token in KEY_LABELS) return KEY_LABELS[token];
  const letter = /^Key([A-Z])$/.exec(token);
  if (letter) return letter[1];
  const digit = /^Digit(\d)$/.exec(token);
  if (digit) return digit[1];
  return token;
}

function prettyShortcut(accelerator: string): string {
  if (!accelerator) return "—";
  const tokens = accelerator.split("+");
  const key = keyLabel(tokens[tokens.length - 1]);
  const mods = tokens
    .slice(0, -1)
    .map((m) => MOD_SYMBOLS[m.trim().toLowerCase()] ?? m)
    .join("");
  return mods + key;
}

function renderShortcut() {
  shortcutBtn.textContent = prettyShortcut(shortcut);
}

function renderOptions(options: LiveOptions) {
  shortcut = options.shortcut;
  if (!capturing) renderShortcut();
  profileSelect.value = options.profile;
  const values: Record<string, boolean> = {
    injection_enabled: options.injection_enabled,
    use_llm: options.use_llm,
    ...options.formatting,
  };
  for (const box of document.querySelectorAll<HTMLInputElement>("[data-opt]")) {
    const key = box.dataset.opt as string;
    if (key in values) box.checked = values[key];
  }
  // Sans moteur configuré, la case n'aurait aucun effet : on l'explique.
  const configured = llmCommand.trim().length > 0;
  llmRow.querySelector("input")!.disabled = !configured;
  llmRow.classList.toggle("disabled", !configured);
  llmHelp.hidden = configured;
}

async function patch(p: OptionsPatch) {
  renderOptions(await invoke<LiveOptions>("set_options", { patch: p }));
}

async function refresh() {
  const snap = await invoke<StatusSnapshot>("get_status");
  renderModel(snap.model);
  if (snap.model.status !== "failed") renderError(snap.last_error);

  if (profileSelect.options.length !== snap.profiles.length) {
    profileSelect.replaceChildren(
      ...snap.profiles.map((p) => new Option(p.label, p.id)),
    );
  }
  llmCommand = snap.settings.llm.command;
  renderOptions(snap.options);
  // L'autorisation ne sert que si on essaie vraiment de coller.
  accessibilityHelp.hidden = snap.accessibility || !snap.options.injection_enabled;

  // Une dictée faite fenêtre fermée arrive ici ; une déjà connue ne change pas
  // la sélection en cours dans l'historique.
  if (snap.last_result) record(snap.last_result);
  const how =
    snap.settings.mode === "push_to_talk"
      ? "maintenez"
      : "appuyez une fois pour démarrer, une fois pour arrêter";
  $("hint").textContent = `Raccourci : ${prettyShortcut(snap.options.shortcut)} (${how}).`;
}

viewGroup.addEventListener("change", () => {
  if (last) renderResult(last);
});

profileSelect.addEventListener("change", () => {
  void patch({ profile: profileSelect.value });
});

for (const box of document.querySelectorAll<HTMLInputElement>("[data-opt]")) {
  box.addEventListener("change", () => {
    const key = box.dataset.opt as keyof OptionsPatch;
    void patch({ [key]: box.checked } as OptionsPatch);
  });
}

// Deux panneaux par-dessus la fenêtre (réglages, latence), un seul ouvert à
// la fois. Chacun est relié au bouton de l'en-tête qui l'ouvre.
type Panel = { el: HTMLElement; opener: HTMLButtonElement; close: HTMLButtonElement };
const panels: Panel[] = [
  { el: panel, opener: panelOpen, close: $<HTMLButtonElement>("settings-close") },
  { el: timingsPanel, opener: $<HTMLButtonElement>("timings-open"), close: $<HTMLButtonElement>("timings-close") },
];

function openPanel(p: Panel) {
  for (const other of panels) if (other !== p && !other.el.hidden) closePanel(other, false);
  p.el.hidden = false;
  p.opener.setAttribute("aria-expanded", "true");
  p.close.focus();
}

function closePanel(p: Panel, refocus = true) {
  // Quitter les réglages en pleine capture laisserait l'app sans raccourci.
  if (p.el === panel && capturing) void endCapture(null);
  p.el.hidden = true;
  p.opener.setAttribute("aria-expanded", "false");
  if (refocus) p.opener.focus();
}

for (const p of panels) {
  p.opener.addEventListener("click", () => (p.el.hidden ? openPanel(p) : closePanel(p)));
  p.close.addEventListener("click", () => closePanel(p));
  p.el.querySelector("[data-close]")!.addEventListener("click", () => closePanel(p));
}

document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || capturing) return;
  const open = panels.find((p) => !p.el.hidden);
  if (open) closePanel(open);
});

const MODIFIER_KEYS = new Set(["Meta", "Control", "Alt", "Shift", "CapsLock"]);

// Traduit une frappe en accélérateur Tauri, ou dit pourquoi elle ne convient pas.
function accelerator(e: KeyboardEvent): { accel: string } | { error: string } {
  if (!e.code) return { error: "Touche non reconnue." };
  const mods: string[] = [];
  if (e.metaKey) mods.push("Cmd");
  if (e.ctrlKey) mods.push("Ctrl");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  // Un raccourci global sans modificateur confisque la touche dans toutes les
  // applications. Les touches F restent permises : c'est le cas d'usage des
  // pédales et boutons programmables.
  if (mods.length === 0 && !/^F\d{1,2}$/.test(e.code)) {
    return { error: "Ajoutez ⌘, ⌥, ⌃ ou ⇧ — ou utilisez une touche F." };
  }
  return { accel: [...mods, e.code].join("+") };
}

function onCaptureKey(e: KeyboardEvent) {
  // Rien ne doit filtrer vers la page pendant la capture.
  e.preventDefault();
  e.stopPropagation();
  if (MODIFIER_KEYS.has(e.key)) return;
  if (e.key === "Escape") {
    void endCapture(null);
    return;
  }
  const parsed = accelerator(e);
  if ("error" in parsed) {
    shortcutError.textContent = parsed.error;
    shortcutError.hidden = false;
    return;
  }
  void endCapture(parsed.accel);
}

async function beginCapture() {
  if (capturing) return;
  capturing = true;
  shortcutBtn.dataset.capturing = "true";
  shortcutBtn.textContent = "Frappez…";
  shortcutError.hidden = true;
  // Sans suspension, frapper le raccourci courant lancerait une dictée.
  await invoke("capture_shortcut", { active: true });
  window.addEventListener("keydown", onCaptureKey, true);
}

async function endCapture(accel: string | null) {
  window.removeEventListener("keydown", onCaptureKey, true);
  capturing = false;
  delete shortcutBtn.dataset.capturing;

  if (accel && accel !== shortcut) {
    try {
      // `set_shortcut` enregistre le nouveau raccourci avant de l'écrire : s'il
      // revient sans erreur, il est déjà actif.
      renderOptions(await invoke<LiveOptions>("set_shortcut", { accelerator: accel }));
      shortcutError.hidden = true;
      return;
    } catch (e) {
      shortcutError.textContent = String(e);
      shortcutError.hidden = false;
    }
  }
  // Abandon, doublon ou refus : on remet celui d'avant.
  await invoke("capture_shortcut", { active: false });
  renderShortcut();
}

shortcutBtn.addEventListener("click", () => void beginCapture());

$<HTMLButtonElement>("open-accessibility").addEventListener("click", () => {
  void invoke("open_accessibility_settings");
});

copy.addEventListener("click", async () => {
  await navigator.clipboard.writeText(text.value);
  copy.textContent = "Copié";
  setTimeout(() => (copy.textContent = "Copier"), 1200);
});

await listen<DictationResult>(EVT_RESULT, (e) => {
  renderError(null);
  record(e.payload);
});
await listen<StateEvent>(EVT_STATE, () => {
  // L'état du modèle, une option ou une erreur a pu changer : on relit
  // l'instantané complet plutôt que de deviner.
  void refresh();
});
// La fenêtre est cachée, pas détruite : on se resynchronise quand elle réapparaît.
document.addEventListener("visibilitychange", () => {
  if (!document.hidden) void refresh();
});
await refresh();
