import { useEffect, useId, useRef, type ButtonHTMLAttributes, type ReactNode } from "react";
import type { Segment } from "./api";
import { speakerLabel } from "./i18n";
import { ACCENTS } from "./theme";

const PATHS: Record<string, ReactNode> = {
  home: <><path d="M3 10.5 12 3l9 7.5" /><path d="M5 9.5V20a1 1 0 0 0 1 1h4v-6h4v6h4a1 1 0 0 0 1-1V9.5" /></>,
  keyboard: <><rect x="2" y="5" width="20" height="14" rx="3" /><path d="M6 9h.01M10 9h.01M14 9h.01M18 9h.01M6 13h.01M18 13h.01M9 16h6M10 13h.01M14 13h.01" /></>,
  wave: <path d="M4 10v4M8 6v12M12 3v18M16 7v10M20 10v4" />,
  upload: <><path d="M12 15V4M7 8.5 12 4l5 4.5" /><path d="M4 15v3a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-3" /></>,
  list: <path d="M4 6h16M4 12h16M4 18h16" />,
  settings: <><circle cx="12" cy="12" r="3" /><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.9 2.9l-.1-.1a1.7 1.7 0 0 0-2.8 1.2V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-2.8-1.2l-.1.1a2 2 0 1 1-2.9-2.9l.1-.1a1.7 1.7 0 0 0-1.2-2.8H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.2-2.8l-.1-.1a2 2 0 1 1 2.9-2.9l.1.1a1.7 1.7 0 0 0 2.8-1.2V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 2.8 1.2l.1-.1a2 2 0 1 1 2.9 2.9l-.1.1a1.7 1.7 0 0 0 1.2 2.8h.1a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1Z" /></>,
  download: <><path d="M12 4v11M7 10.5 12 15l5-4.5" /><path d="M4 15v3a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-3" /></>,
  copy: <><rect x="9" y="9" width="11" height="11" rx="2.5" /><path d="M5 15V6a2 2 0 0 1 2-2h9" /></>,
  trash: <path d="M4 7h16M10 11v6M14 11v6M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V4h6v3" />,
  mic: <><rect x="9" y="3" width="6" height="11" rx="3" /><path d="M5 11a7 7 0 0 0 14 0M12 18v3" /></>,
  moon: <path d="M20.8 13.3A9 9 0 0 1 10.7 3.2a9 9 0 1 0 10.1 10.1Z" />,
  sun: <><circle cx="12" cy="12" r="4" /><path d="M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M5 19l1.5-1.5m11-11L19 5" /></>,
  stop: <rect x="6" y="6" width="12" height="12" rx="2.5" fill="currentColor" stroke="none" />,
  check: <path d="m5 12.5 4.5 4.5L19 7.5" />,
  x: <path d="M6 6l12 12M18 6 6 18" />,
  folder: <path d="M3 7a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V18a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z" />,
  refresh: <><path d="M20 12a8 8 0 1 1-2.6-5.9" /><path d="M20 4v5h-5" /></>,
  users: <><circle cx="9" cy="8" r="3.5" /><path d="M2.5 20a6.5 6.5 0 0 1 13 0M16 4.6a3.5 3.5 0 0 1 0 6.8M18 14.5a6.5 6.5 0 0 1 3.5 5.5" /></>,
  chevron: <path d="m9 6 6 6-6 6" />,
  shield: <path d="M12 3 4.5 6v5.5c0 4.5 3 8 7.5 9.5 4.5-1.500 7.500-5 7.500-9.500V6Z" />,
  help: <><circle cx="12" cy="12" r="9" /><path d="M9.500 9.500a2.600 2.600 0 1 1 3.700 2.300c-.800.400-1.200 1-1.200 1.900M12 17h.010" /></>,
  file: <><path d="M6 3h8l5 5v11a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z" /><path d="M14 3v5h5M8 13h8M8 17h5" /></>,
  logout: <path d="M9 4H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h3M15 8l4 4-4 4M19 12H9" />,
  pencil: <path d="M4 20h4L19 9l-4-4L4 16ZM13.500 6.500l4 4" />,
  plus: <path d="M12 5v14M5 12h14" />,
  box: <><path d="M21 8 12 3 3 8v8l9 5 9-5Z" /><path d="m3 8 9 5 9-5M12 13v8" /></>,
};

export function Icon({ name, size = 20 }: { name: string; size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
      {PATHS[name]}
    </svg>
  );
}

type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & { variant?: "accent" | "surface" | "ghost" | "danger" | "white"; size?: "large" | "medium" | "small"; icon?: string };

export function Button({ variant = "accent", size = "medium", icon, children, className = "", ...rest }: ButtonProps) {
  return (
    <button className={`button ${variant} ${size} ${className}`} {...rest}>
      {icon && <Icon name={icon} size={size === "small" ? 16 : 20} />}
      {children && <span>{children}</span>}
    </button>
  );
}

export function Switch({ checked, onChange, disabled, label }: { checked: boolean; onChange: (value: boolean) => void; disabled?: boolean; label: string }) {
  return <button role="switch" aria-checked={checked} aria-label={label} disabled={disabled} className="switch" onClick={() => onChange(!checked)}><i /></button>;
}

type SegmentOption<T> = { value: T; label: string; icon?: string; lang?: string };

export function Segmented<T extends boolean | string>({ label, value, options, onChange }: {
  label: string; value: T; options: [SegmentOption<T>, SegmentOption<T>]; onChange: (value: T) => void;
}) {
  const name = useId();
  return (
    <span className="segmented" role="radiogroup" aria-label={label}>
      {options.map((option) => (
        <label key={String(option.value)} lang={option.lang}>
          <input type="radio" name={name} value={String(option.value)} checked={value === option.value} onChange={() => onChange(option.value)} />
          {option.icon && <Icon name={option.icon} size={16} />}{option.label}
        </label>
      ))}
    </span>
  );
}

export function Row({ icon, title, sub, right, onClick }: { icon?: string; title: ReactNode; sub?: ReactNode; right?: ReactNode; onClick?: () => void }) {
  const body = (
    <>
      {icon && <span className="row-icon"><Icon name={icon} size={22} /></span>}
      <span className="row-text"><b>{title}</b>{sub && <small>{sub}</small>}</span>
      {right ?? (onClick && <span className="row-chevron"><Icon name="chevron" size={18} /></span>)}
    </>
  );
  return onClick ? <button className="row clickable" onClick={onClick}>{body}</button> : <div className="row">{body}</div>;
}

export function Progress({ value }: { value: number }) {
  return <div className="progress"><i style={{ width: `${Math.max(0, Math.min(100, value))}%` }} /></div>;
}

export function Meter({ level, active }: { level: number; active: boolean }) {
  const bars = [0.45, 0.8, 1, 0.7, 0.4];
  return (
    <span className={`meter ${active ? "active" : ""}`}>
      {bars.map((weight, i) => <i key={i} style={{ height: `${18 + Math.min(1, level * 3.5) * weight * 82}%` }} />)}
    </span>
  );
}

/** Speaker 1 sits on the left in a neutral bubble, the others on the right in their own colour. */
export function Bubbles({ segments, pending, stick }: { segments: Segment[]; pending?: boolean; stick?: boolean }) {
  const end = useRef<HTMLDivElement>(null);
  useEffect(() => { if (stick) end.current?.scrollIntoView({ block: "end" }); }, [segments, pending, stick]);
  return (
    <div className="bubbles">
      {segments.map((segment, i) => {
        const index = parseInt(segment.speaker, 10) || 1;
        const own = index > 1;
        return (
          <div key={`${segment.startMs}-${i}`} className={`bubble ${own ? "own" : ""}`} style={own ? { background: ACCENTS[(index - 2) % ACCENTS.length] === ACCENTS[0] ? "var(--accent)" : ACCENTS[(index - 2) % ACCENTS.length] } : undefined}>
            <small>{speakerLabel(segment.speaker)}</small>
            {segment.text}
          </div>
        );
      })}
      {pending && <div className="bubble typing"><i /><i /><i /></div>}
      <div ref={end} />
    </div>
  );
}

export const plainText = (segments: Segment[]) => segments.map((s) => s.text).join(" ");

export function transcriptText(segments: Segment[]) {
  if (!segments.some((s) => s.speaker)) return plainText(segments);
  const lines: string[] = [];
  let last = "\u0000";
  for (const segment of segments) {
    if (segment.speaker === last) lines[lines.length - 1] += " " + segment.text;
    else lines.push(`${speakerLabel(segment.speaker)}: ${segment.text}`);
    last = segment.speaker;
  }
  return lines.join("\n\n");
}
