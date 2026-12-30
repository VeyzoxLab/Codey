// Keep offline task sorting, search ranking, and context health available
// when a webview disables WebAssembly.
function localPriority(priority, days, done) {
  if ((done | 0) !== 0) return -1
  const due = Math.max(-365, days | 0)
  const weight = Math.max(0, Math.min(2, priority | 0)) * 400
  if (due < 0) return 3600 + weight - due
  if (due === 0) return 2400 + weight
  if (due <= 7) return 1200 + weight + 8 - due
  if (due <= 365) return weight + 366 - due
  return weight
}

function localScoreMatch(queryLen, textLen, exact, prefix, boundary, pos) {
  const ql = queryLen | 0
  const tl = textLen | 0
  const p = pos | 0
  if (ql <= 0 || tl <= 0 || p < 0) return 0
  const base = (exact | 0) !== 0 ? 1000 : (prefix | 0) !== 0 ? 700 : (boundary | 0) !== 0 ? 450 : 200
  const posClamped = p > 120 ? 120 : p
  const diff = tl - ql
  const extra = diff < 0 ? 0 : diff > 160 ? 160 : diff
  const raw = base - posClamped - ((extra / 2) | 0)
  return raw < 1 ? 1 : raw
}

function localContextHealth(usedBytes, maxBytes, msgCount, maxMsgs) {
  const ub = usedBytes | 0
  const mb = maxBytes | 0
  const mc = msgCount | 0
  const mm = maxMsgs | 0
  let bytePct = 0
  if (mb > 0 && ub > 0) {
    if (mb >= 1024) {
      const u = (ub / 1024) | 0
      const m = (mb / 1024) | 0
      bytePct = m <= 0 ? 100 : Math.trunc((u * 100) / m)
    } else {
      bytePct = Math.trunc((ub * 100) / mb)
    }
  }
  const msgPct = mm > 0 && mc > 0 ? Math.trunc((mc * 100) / mm) : 0
  const peak = bytePct > msgPct ? bytePct : msgPct
  return peak < 0 ? 0 : peak > 100 ? 100 : peak
}

export async function loadBlood() {
  try {
    const response = await fetch(new URL('./priority.wasm', import.meta.url))
    if (!response.ok) {
      return {
        rank_task: localPriority,
        score_match: localScoreMatch,
        context_health: localContextHealth,
        wasm: false,
      }
    }
    const { instance } = await WebAssembly.instantiate(await response.arrayBuffer())
    instance.exports.__wasm_call_ctors?.()
    const ex = instance.exports
    return {
      rank_task: ex.rank_task ?? localPriority,
      score_match: ex.score_match ?? localScoreMatch,
      context_health: ex.context_health ?? localContextHealth,
      wasm: typeof ex.rank_task === 'function',
    }
  } catch {
    return {
      rank_task: localPriority,
      score_match: localScoreMatch,
      context_health: localContextHealth,
      wasm: false,
    }
  }
}

export async function loadPriority() {
  return (await loadBlood()).rank_task
}
