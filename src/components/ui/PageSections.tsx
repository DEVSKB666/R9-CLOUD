import { type ReactNode } from "react";
import { motion } from "motion/react";
import { BlurText, SpotlightCard, Squares } from "../reactbits";
import { useEffects } from "../../motion/EffectsProvider";
import { GlassSwitch } from "../glassyui/glass-switch";
import { t } from "../../lib/i18n";

// Page header, panel card and toggle shared by the Settings and Admin pages.
export function TabUnderline({ active, id }: { active: boolean; id: string }) {
  const { level } = useEffects();
  if (!active || level === "off") return null;
  return <motion.span layoutId={id} className="tab-underline" transition={{ type: "spring", stiffness: 420, damping: 36 }} />;
}
export function Heading({
  eyebrow,
  title,
  subtitle,
}: {
  eyebrow: string;
  title: string;
  subtitle: string;
}) {
  void eyebrow;
  return (
    <div className="page-heading page-banner">
      <Squares squareSize={34} speed={0.2} />
      <div>
        <BlurText text={t(title)} />
        <p>{t(subtitle)}</p>
      </div>
    </div>
  );
}
export function Panel({
  icon,
  title,
  subtitle,
  children,
}: {
  icon: ReactNode;
  title: string;
  subtitle: string;
  children: ReactNode;
}) {
  return (
    <SpotlightCard as="section" className="panel">
      <div className="panel-heading">
        <div>
          {icon}
          <div>
            <h2>{t(title)}</h2>
            <p>{t(subtitle)}</p>
          </div>
        </div>
      </div>
      {children}
    </SpotlightCard>
  );
}
export function Toggle({
  label,
  checked,
  onChange,
  disabled = false,
}: {
  label: string;
  checked: boolean;
  onChange: (v: boolean) => void;
  disabled?: boolean;
}) {
  return (
    <label className="preference-toggle">
      <span>{t(label)}</span>
      <GlassSwitch
        checked={checked}
        onCheckedChange={onChange}
        disabled={disabled}
        aria-label={t(label)}
      />
    </label>
  );
}
