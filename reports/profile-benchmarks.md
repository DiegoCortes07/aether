# Registro de Benchmarks por Perfil (Gentle Shell - Aether)

*Última actualización: `2026-11-07T04:55:17.958Z`*
*Perfil activo actual: `claude-only-balanced`*
*Total de tareas históricas indexadas: `200`*

## Comparativa Consolidada

| Perfil | Tareas | Duración Mediana (p50) | Duración Promedio | Tool Calls | Errores Tools | Errores Compilación | Modelos |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :--- |
| **Fase 3: Opus 5.5 + Sonnet 5.5 + DeepSeek Flash** ⭐ **(Actual)** | 11 | **74s (~1.2m)** | 235s | 238 | 1 (0.4%) | **0** | deepseek-flash (9), claude-sonnet-5-5 (2) |
| **Fase 2: Claude-only (Sonnet 5.5 + Haiku 5.5)** | 63 | **154s (~2.6m)** | 194s | 1066 | 39 (3.7%) | **2** | claude-sonnet-5-5 (57), deepseek-flash (3), claude-haiku-5-5 (3) |
| **Fase 0/1: Flota Codex (Sol + Terra + Luna)** | 66 | **165s (~2.8m)** | 234s | 1036 | 73 (7%) | **30** | gpt-6.1-terra (33), gpt-6.1-sol (24), gpt-6-luna (9) |

---

### Conclusiones de Rendimiento y Error

- **Velocidad:** El perfil actual (74s p50) es **2.1x más rápido** que la Fase 2 (154s) y **2.2x más rápido** que la flota Codex inicial (165s).
- **Precisión de herramientas:** La tasa de fallos de tools cayó a **0.4%** (vs 3.7% en Fase 2 y 7% en Codex).
- **Compilación Rust:** **0 fallos de compilación** en la Fase 3, frente a los **30 fallos** acumulados en la etapa de Codex.
