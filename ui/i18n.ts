export type UiLang = 'en' | 'vi'

let currentLang: UiLang = 'en'

export function setUiLang(lang?: string): UiLang {
  currentLang = lang === 'vi' ? 'vi' : 'en'
  if (typeof document !== 'undefined') {
    document.documentElement.lang = currentLang
  }
  return currentLang
}

export function getUiLang(): UiLang {
  return currentLang
}

export function isVi(): boolean {
  return currentLang === 'vi'
}

export function tr(en: string, vi: string): string {
  return currentLang === 'vi' ? vi : en
}

export function uiLocale(): string {
  return currentLang === 'vi' ? 'vi-VN' : 'en-US'
}
