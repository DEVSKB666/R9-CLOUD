import { useId } from "react";
import { CheckCircle2 } from "lucide-react";
import { t } from "../lib/i18n";

export type Language = "th" | "en";

/** Flag of Thailand: red, white, blue (double height), white, red. */
export function FlagTH({ className }: { className?: string }) {
  return (
    <svg className={className} viewBox="0 0 9 6" aria-hidden="true" focusable="false">
      <rect width="9" height="6" fill="#A51931" />
      <rect y="1" width="9" height="4" fill="#F4F5F8" />
      <rect y="2" width="9" height="2" fill="#2D2A4A" />
    </svg>
  );
}

/** Union Jack, cropped to the same 3:2 box as the Thai flag. */
export function FlagGB({ className }: { className?: string }) {
  const id = useId().replace(/:/g, "");
  return (
    <svg className={className} viewBox="0 0 60 30" preserveAspectRatio="xMidYMid slice" aria-hidden="true" focusable="false">
      <clipPath id={`${id}s`}>
        <path d="M0,0 v30 h60 v-30 z" />
      </clipPath>
      <clipPath id={`${id}t`}>
        <path d="M30,15 h30 v15 z v15 h-30 z h-30 v-15 z v-15 h30 z" />
      </clipPath>
      <g clipPath={`url(#${id}s)`}>
        <path d="M0,0 v30 h60 v-30 z" fill="#012169" />
        <path d="M0,0 L60,30 M60,0 L0,30" stroke="#FFFFFF" strokeWidth="6" />
        <path d="M0,0 L60,30 M60,0 L0,30" clipPath={`url(#${id}t)`} stroke="#C8102E" strokeWidth="4" />
        <path d="M30,0 v30 M0,15 h60" stroke="#FFFFFF" strokeWidth="10" />
        <path d="M30,0 v30 M0,15 h60" stroke="#C8102E" strokeWidth="6" />
      </g>
    </svg>
  );
}

const LANGUAGES: { id: Language; label: string; Flag: typeof FlagTH }[] = [
  { id: "th", label: "ไทย", Flag: FlagTH },
  { id: "en", label: "English", Flag: FlagGB },
];

/** Language choice as two flag buttons; each name is written in its own language. */
export function LanguagePicker({
  value,
  onChange,
  disabled,
}: {
  value: Language;
  onChange: (language: Language) => void;
  disabled?: boolean;
}) {
  return (
    <div className="language-picker" role="radiogroup" aria-label={t("Language")}>
      {LANGUAGES.map(({ id, label, Flag }) => (
        <button
          key={id}
          type="button"
          role="radio"
          aria-checked={value === id}
          lang={id}
          className={`language-option${value === id ? " selected" : ""}`}
          disabled={disabled}
          onClick={() => value !== id && onChange(id)}
        >
          <Flag className="language-flag" />
          <span>{label}</span>
          {value === id && <CheckCircle2 size={14} aria-hidden="true" />}
        </button>
      ))}
    </div>
  );
}
