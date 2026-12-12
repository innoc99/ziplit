import { invoke } from "@tauri-apps/api/core";
import translations from "../../locales.json";

export const names = Object.fromEntries(
  Object.entries(translations).map(([code, catalog]) => [code, catalog._name]),
);

export let locale = "en";
export let preference = "auto";

export function t(key) {
  return translations[locale][key] ?? translations.en[key] ?? key;
}

export function items(count) {
  return count.toLocaleString(locale) + (locale === "en" && count === 1 ? " item" : t("개 항목"));
}

export async function language(code) {
  const settings = code
    ? await invoke("set_language", { code })
    : await invoke("language_settings");
  if (settings && Object.hasOwn(names, settings[1])) {
    [preference, locale] = settings;
  }
  document.documentElement.lang = locale;
  return preference;
}
