import type { Settings } from "./api";

export const ACCENTS = ["#3AA8FD", "#7C6CFF", "#22A862", "#F08A00", "#FF5C8A", "#0FA3B5"];
export const TEXT_SCALE = [0.88, 1, 1.15, 1.3];
const DARK = [["#1D1D1D", "#2C2C2E"], ["#000000", "#1C1C1E"], ["#10141F", "#1D2433"]];
const LIGHT = [["#F2F2F7", "#FFFFFF"], ["#F6F1EA", "#FFFDF9"], ["#E9F0F7", "#FFFFFF"]];

export const toneBackground = (light: boolean, tone: number) => (light ? LIGHT : DARK)[tone][0];

function mix(from: string, to: string, amount: number) {
  const channel = (hex: string, i: number) => parseInt(hex.slice(1 + i * 2, 3 + i * 2), 16);
  return "#" + [0, 1, 2].map((i) => Math.round(channel(from, i) + (channel(to, i) - channel(from, i)) * amount).toString(16).padStart(2, "0")).join("");
}

/** Same palette rules as AppTheme.java in the Android app. */
export function applyTheme(settings: Settings) {
  const { light } = settings;
  const tone = Math.min(settings.tone, DARK.length - 1);
  const [bg, surface] = (light ? LIGHT : DARK)[tone];
  const ink = light ? "#1C1C1E" : "#FFFFFF";
  const standard = tone === 0;
  const dock = standard ? (light ? "#FFFFFF" : "#252527") : light ? surface : mix(bg, surface, 0.5);
  const colors: Record<string, string> = {
    accent: ACCENTS[settings.accent] ?? ACCENTS[0],
    bg, surface, ink,
    muted: light ? "#6E6E73" : "#99989E",
    hover: light ? "rgba(0,0,0,.05)" : "rgba(255,255,255,.06)",
    line: standard ? (light ? "#E3E3E8" : "#414146") : mix(surface, ink, light ? 0.11 : 0.12),
    pressed: standard ? (light ? "#E5E5EA" : "#414146") : mix(surface, ink, 0.11),
    off: standard ? (light ? "#E5E5EA" : "#3A3A3C") : mix(surface, ink, light ? 0.1 : 0.08),
    dock,
    stroke: standard ? (light ? "#DCDCE1" : "#414143") : mix(dock, ink, light ? 0.14 : 0.12),
    selected: standard ? (light ? "#E9E9EE" : "#2C2C2E") : light ? mix(surface, ink, 0.09) : surface,
  };
  const root = document.documentElement;
  for (const [name, value] of Object.entries(colors)) root.style.setProperty(`--${name}`, value);
  root.style.fontSize = `${16 * (TEXT_SCALE[settings.text] ?? 1)}px`;
  root.style.colorScheme = light ? "light" : "dark";
  root.dataset.motion = settings.animations ? "on" : "off";
  root.lang = settings.language;
}
