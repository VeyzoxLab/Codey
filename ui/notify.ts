// Approval notification chime (Web Audio API) & Desktop Notification helper.
// Safe no-op in headless/restricted environments and debounced for parallel approvals.

let audioCtx: AudioContext | null = null
let lastChimeAt = 0
let askedPermission = false

function getAudioContext(): AudioContext | null {
  if (typeof window === 'undefined') return null
  const Ctor =
    window.AudioContext ||
    (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext
  if (!Ctor) return null
  if (!audioCtx || audioCtx.state === 'closed') {
    audioCtx = new Ctor()
  }
  return audioCtx
}

export function unlockAudio() {
  try {
    const ctx = getAudioContext()
    if (ctx && ctx.state === 'suspended') {
      void ctx.resume().catch(() => {})
    }
  } catch {
    // Ignore autoplay/audio device restrictions
  }
}

export function playApprovalSound(force = false) {
  try {
    const nowMs = Date.now()
    if (!force && nowMs - lastChimeAt < 900) return
    lastChimeAt = nowMs

    const ctx = getAudioContext()
    if (!ctx) return
    if (ctx.state === 'suspended') {
      void ctx.resume().catch(() => {})
    }

    const t = ctx.currentTime

    // Note 1: soft E5 sine
    const osc1 = ctx.createOscillator()
    const g1 = ctx.createGain()
    osc1.type = 'sine'
    osc1.frequency.setValueAtTime(659.25, t)
    g1.gain.setValueAtTime(0.0008, t)
    g1.gain.exponentialRampToValueAtTime(0.11, t + 0.015)
    g1.gain.exponentialRampToValueAtTime(0.0008, t + 0.19)
    osc1.connect(g1)
    g1.connect(ctx.destination)
    osc1.start(t)
    osc1.stop(t + 0.2)

    // Note 2: gentle B5 sine + subtle triangle harmonic
    const osc2 = ctx.createOscillator()
    const g2 = ctx.createGain()
    osc2.type = 'sine'
    osc2.frequency.setValueAtTime(987.77, t + 0.09)
    g2.gain.setValueAtTime(0.0008, t + 0.09)
    g2.gain.exponentialRampToValueAtTime(0.095, t + 0.108)
    g2.gain.exponentialRampToValueAtTime(0.0006, t + 0.4)
    osc2.connect(g2)
    g2.connect(ctx.destination)
    osc2.start(t + 0.09)
    osc2.stop(t + 0.42)

    const harm = ctx.createOscillator()
    const gh = ctx.createGain()
    harm.type = 'triangle'
    harm.frequency.setValueAtTime(987.77, t + 0.09)
    gh.gain.setValueAtTime(0.0005, t + 0.09)
    gh.gain.exponentialRampToValueAtTime(0.024, t + 0.108)
    gh.gain.exponentialRampToValueAtTime(0.0005, t + 0.36)
    harm.connect(gh)
    gh.connect(ctx.destination)
    harm.start(t + 0.09)
    harm.stop(t + 0.38)
  } catch {
    // Ignore audio errors in headless browsers or devices without audio output
  }
}

export function requestNotificationPermission(explicit = false) {
  try {
    if (typeof Notification === 'undefined') return
    if (typeof navigator !== 'undefined' && navigator.webdriver) return
    if (Notification.permission !== 'default') return
    if (!explicit && askedPermission) return
    askedPermission = true
    void Notification.requestPermission().catch(() => {})
  } catch {
    // Ignore unsupported Notification environments
  }
}

export function notifyDesktop(
  title: string,
  body: string,
  tag: string,
  onFocus?: () => void,
) {
  try {
    if (typeof Notification === 'undefined') return
    if (Notification.permission !== 'granted') return
    if (!document.hidden && document.hasFocus()) return
    const n = new Notification(title, { body, tag, silent: true })
    n.onclick = () => {
      try {
        window.focus()
        onFocus?.()
        n.close()
      } catch {
        // ignore
      }
    }
  } catch {
    // Ignore notification errors
  }
}
