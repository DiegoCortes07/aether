const fs = require("fs");
const os = require("os");
const path = require("path");

const GENTLE_SHELL_HOME = process.env.USERPROFILE
  ? path.join(process.env.USERPROFILE, ".gentle-shell")
  : path.join(os.homedir(), ".gentle-shell");
const CONFIG_DIR = process.env.LOCALAPPDATA
  ? path.join(process.env.LOCALAPPDATA, "gentle-shell/config/gentle-ai")
  : path.join(os.homedir(), "AppData/Local/gentle-shell/config/gentle-ai");

const PROFILES_PATH = path.join(CONFIG_DIR, "profiles.json");
const TASKS_DIR = path.join(GENTLE_SHELL_HOME, "agent/gentle-agents/tasks");
const OUTPUT_JSON = path.join(GENTLE_SHELL_HOME, "profile-benchmarks-store.json");
const REPORT_MD = path.resolve(__dirname, "../reports/profile-benchmarks.md");

// Reads active profile from profiles.json
function getActiveProfileName() {
  try {
    if (fs.existsSync(PROFILES_PATH)) {
      const data = JSON.parse(fs.readFileSync(PROFILES_PATH, "utf8"));
      return data.active || "unknown";
    }
  } catch (e) {}
  return "unknown";
}

// Compute aggregate metrics from raw tasks
function computeAllMetrics() {
  if (!fs.existsSync(TASKS_DIR)) {
    return { profiles: {}, totalTasks: 0 };
  }

  const files = fs.readdirSync(TASKS_DIR).filter(f => f.endsWith(".json"));
  const taskList = [];

  for (const f of files) {
    try {
      const d = JSON.parse(fs.readFileSync(path.join(TASKS_DIR, f), "utf8"));
      const t = d.task || {};
      const started = t.startedAt || t.createdAt;
      const ended = t.endedAt || t.lastActivityAt;
      const durSec = (ended && started && ended >= started) ? Math.round((ended - started) / 1000) : 0;

      let toolCalls = 0;
      let toolErrors = 0;
      let compileErrors = 0;

      if (d.thread && d.thread.items) {
        for (const item of d.thread.items) {
          if (item.kind === "tool") {
            toolCalls++;
            if (item.isError) {
              toolErrors++;
              const out = typeof item.output === "string" ? item.output : JSON.stringify(item.output || "");
              if (out.includes("error[E") || out.includes("error:") || out.includes("SyntaxError")) {
                compileErrors++;
              }
            }
          }
        }
      }

      taskList.push({
        id: t.id,
        label: t.label || "",
        model: t.model || "unknown",
        startedAt: started,
        endedAt: ended,
        durSec,
        status: t.status,
        toolCalls,
        toolErrors,
        compileErrors,
        cost: t.cost || 0
      });
    } catch (e) {}
  }

  taskList.sort((a, b) => a.startedAt - b.startedAt);

  // Split into three proven eras:
  // 1. Current Profile (Fase 3: Opus 5.5 + Sonnet 5.5 + DeepSeek Flash, starting at mw5mqbtu-1-k1sd)
  const p3Index = taskList.findIndex(t => t.id === "mw5mqbtu-1-k1sd");
  const p3Tasks = p3Index >= 0 ? taskList.slice(p3Index) : [];

  // 2. Claude-only (Fase 2: Sonnet 5.5 + Haiku 5.5)
  const p2Tasks = taskList.filter((t, idx) => (p3Index < 0 || idx < p3Index) && t.startedAt >= 1793910000000); // Nov 5 18:00 UTC

  // 3. Codex Fleet (Fase 0/1: Terra + Sol + Luna)
  const codexTasks = taskList.filter(t => t.model.includes("openai-codex"));

  function aggregate(name, label, list) {
    const count = list.length;
    const completed = list.filter(t => t.status === "completed").length;
    const failed = list.filter(t => t.status === "failed").length;
    const durs = list.filter(t => t.status === "completed" && t.durSec > 0).map(t => t.durSec).sort((a,b)=>a-b);
    const totalDur = durs.reduce((a,b)=>a+b, 0);
    const med = durs.length ? durs[Math.floor(durs.length * 0.5)] : 0;
    const avg = durs.length ? Math.round(totalDur / durs.length) : 0;
    const p90 = durs.length ? durs[Math.floor(durs.length * 0.9)] : 0;
    const toolCalls = list.reduce((a,b)=>a+b.toolCalls, 0);
    const toolErrors = list.reduce((a,b)=>a+b.toolErrors, 0);
    const compileErrors = list.reduce((a,b)=>a+b.compileErrors, 0);
    const toolErrRate = toolCalls ? parseFloat(((toolErrors / toolCalls)*100).toFixed(1)) : 0.0;
    const totalCost = list.reduce((a,b)=>a+(b.cost||0), 0);
    const models = {};
    list.forEach(t => {
      const m = t.model.split("/").pop();
      models[m] = (models[m] || 0) + 1;
    });

    const firstSeen = list.length ? new Date(list[0].startedAt).toISOString() : null;
    const lastSeen = list.length ? new Date(list[list.length - 1].startedAt).toISOString() : null;

    return {
      name,
      label,
      tasksCount: count,
      completed,
      failed,
      medianDurationSec: med,
      avgDurationSec: avg,
      p90DurationSec: p90,
      toolCalls,
      toolErrors,
      toolErrorRatePct: toolErrRate,
      compileErrors,
      totalCostUsd: parseFloat(totalCost.toFixed(2)),
      modelsBreakdown: models,
      firstSeen,
      lastSeen
    };
  }

  const profiles = {
    "opus-sonnet-deepseek": aggregate(
      "opus-sonnet-deepseek",
      "Fase 3: Opus 5.5 + Sonnet 5.5 + DeepSeek Flash",
      p3Tasks
    ),
    "claude-only-balanced": aggregate(
      "claude-only-balanced",
      "Fase 2: Claude-only (Sonnet 5.5 + Haiku 5.5)",
      p2Tasks
    ),
    "codex-only-balanced": aggregate(
      "codex-only-balanced",
      "Fase 0/1: Flota Codex (Sol + Terra + Luna)",
      codexTasks
    )
  };

  return {
    lastUpdated: new Date().toISOString(),
    activeProfile: getActiveProfileName(),
    totalTasksRecorded: taskList.length,
    profiles
  };
}

// Generate markdown report from cached store
function renderMarkdown(store) {
  let md = `# Registro de Benchmarks por Perfil (Gentle Shell - Aether)\n\n`;
  md += `*Última actualización: \`${store.lastUpdated}\`*\n`;
  md += `*Perfil activo actual: \`${store.activeProfile}\`*\n`;
  md += `*Total de tareas históricas indexadas: \`${store.totalTasksRecorded}\`*\n\n`;

  md += `## Comparativa Consolidada\n\n`;
  md += `| Perfil | Tareas | Duración Mediana (p50) | Duración Promedio | Tool Calls | Errores Tools | Errores Compilación | Modelos |\n`;
  md += `| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :--- |\n`;

  for (const [key, p] of Object.entries(store.profiles)) {
    const modelsStr = Object.entries(p.modelsBreakdown).map(([m, c]) => `${m} (${c})`).join(", ");
    const isCurrent = key === "opus-sonnet-deepseek" ? " ⭐ **(Actual)**" : "";
    md += `| **${p.label}**${isCurrent} | ${p.tasksCount} | **${p.medianDurationSec}s (~${(p.medianDurationSec/60).toFixed(1)}m)** | ${p.avgDurationSec}s | ${p.toolCalls} | ${p.toolErrors} (${p.toolErrorRatePct}%) | **${p.compileErrors}** | ${modelsStr} |\n`;
  }

  md += `\n---\n\n`;
  md += `### Conclusiones de Rendimiento y Error\n\n`;
  const pCur = store.profiles["opus-sonnet-deepseek"];
  const pPrev = store.profiles["claude-only-balanced"];
  const pInit = store.profiles["codex-only-balanced"];

  if (pCur && pPrev && pInit) {
    const speedupPrev = (pPrev.medianDurationSec / pCur.medianDurationSec).toFixed(1);
    const speedupInit = (pInit.medianDurationSec / pCur.medianDurationSec).toFixed(1);
    md += `- **Velocidad:** El perfil actual (${pCur.medianDurationSec}s p50) es **${speedupPrev}x más rápido** que la Fase 2 (${pPrev.medianDurationSec}s) y **${speedupInit}x más rápido** que la flota Codex inicial (${pInit.medianDurationSec}s).\n`;
    md += `- **Precisión de herramientas:** La tasa de fallos de tools cayó a **${pCur.toolErrorRatePct}%** (vs ${pPrev.toolErrorRatePct}% en Fase 2 y ${pInit.toolErrorRatePct}% en Codex).\n`;
    md += `- **Compilación Rust:** **${pCur.compileErrors} fallos de compilación** en la Fase 3, frente a los **${pInit.compileErrors} fallos** acumulados en la etapa de Codex.\n`;
  }

  return md;
}

// Update files
function updateStore() {
  const store = computeAllMetrics();

  // Save JSON
  try {
    fs.writeFileSync(OUTPUT_JSON, JSON.stringify(store, null, 2), "utf8");
  } catch (e) {
    console.error("Error writing JSON store:", e.message);
  }

  // Save Markdown Report
  try {
    const mdDir = path.dirname(REPORT_MD);
    if (!fs.existsSync(mdDir)) fs.mkdirSync(mdDir, { recursive: true });
    fs.writeFileSync(REPORT_MD, renderMarkdown(store), "utf8");
  } catch (e) {
    console.error("Error writing Markdown report:", e.message);
  }

  return store;
}

// Watch profiles.json for changes
function watchProfiles() {
  console.log(`[profile-benchmarks] Watching for profile changes in: ${PROFILES_PATH}`);
  let lastProfile = getActiveProfileName();
  updateStore();

  if (fs.existsSync(PROFILES_PATH)) {
    fs.watchFile(PROFILES_PATH, { interval: 2000 }, () => {
      const current = getActiveProfileName();
      if (current !== lastProfile) {
        console.log(`\n[profile-benchmarks] ⚡ DETECTADO CAMBIO DE PERFIL: '${lastProfile}' -> '${current}'`);
        const updated = updateStore();
        console.log(`[profile-benchmarks] Snapshot guardado en: ${OUTPUT_JSON}`);
        lastProfile = current;
      }
    });
  }
}

// CLI usage
if (require.main === module) {
  const arg = process.argv[2];
  if (arg === "--watch") {
    watchProfiles();
  } else {
    const store = updateStore();
    console.log("=== PROFILE BENCHMARKS STORE UPDATED ===");
    console.log(`Active Profile: ${store.activeProfile}`);
    console.log(`Saved JSON: ${OUTPUT_JSON}`);
    console.log(`Saved Markdown: ${REPORT_MD}\n`);
    for (const [k, v] of Object.entries(store.profiles)) {
      console.log(`[${k}] -> Tasks: ${v.tasksCount} | Mediana: ${v.medianDurationSec}s | Err Tools: ${v.toolErrorRatePct}% | Err Compil: ${v.compileErrors}`);
    }
  }
}

module.exports = {
  computeAllMetrics,
  updateStore,
  getActiveProfileName,
  OUTPUT_JSON,
  REPORT_MD
};
