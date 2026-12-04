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
const timingsSummary = $<HTMLElement>("timings-summary");

// La fenêtre est cachée, pas détruite : on garde la dernière dictée pour
// pouvoir basculer entre texte final, texte nettoyé et transcription brute
// sans redemander quoi que ce soit au cœur de l'app.
let last: DictationResult | null = null;
// Commande du sidecar de reformulation, relue à chaque instantané : elle décide
// si la case « Reformuler » a un sens.
let llmCommand = "";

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
  // Le détail par étape est replié : le résumé doit suffire au coup d'œil.
  const seconds = (result.timings.total_ms / 1000).toFixed(2).replace(".", ",");
  timingsSummary.textContent = `${seconds} s · ${result.word_count} mots`;

  const steps = [injectionLabel(result.injection)];
  if (result.reformatted) steps.push("Reformulé et vérifié.");
  if (result.notice) steps.push(result.notice);
  statusLine.textContent = steps.join(" ");

  renderFidelity(result.fidelity, result.reformatted);
  meta.textContent =
    `${result.word_count} mots · profil ${result.profile} · ${result.audio_secs.toFixed(1)} s ` +
    `enregistrées dont ${result.voiced_secs.toFixed(1)} s de parole`;
}

function renderOptions(options: LiveOptions) {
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

  if (snap.last_result) renderResult(snap.last_result);
  const how =
    snap.settings.mode === "push_to_talk"
      ? "maintenez"
      : "appuyez une fois pour démarrer, une fois pour arrêter";
  $("hint").textContent = `Raccourci : ${snap.settings.shortcut} (${how}).`;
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
  renderResult(e.payload);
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
