import { useDeferredValue, useEffect, useState } from "react";
import { ExternalLink, Info, Scale, Sparkles, Users } from "lucide-react";
import { GlassButton } from "../../components/glassyui/glass-button";
import { GlassSwitch } from "../../components/glassyui/glass-switch";
import { Panel } from "../../components/ui/PageSections";
import { openAdminWeb } from "../../lib/api";
import { t } from "../../lib/i18n";
import { useUpdates } from "../../lib/updates";
import { INTRO_ALWAYS } from "../../launch/Boot";
import { COPYRIGHT } from "../../launch/LaunchScreen";
import { brand, members } from "../../launch/members";
import "./about.css";

type License = { kind: "npm" | "rust"; name: string; version: string; license: string };

function readFlag(key: string) {
  try {
    return localStorage.getItem(key) === "1";
  } catch {
    return false;
  }
}

/** The open-source packages inside the app, loaded only when asked for. */
function OpenSource() {
  const [list, setList] = useState<License[] | null>(null);
  const [query, setQuery] = useState("");
  const q = useDeferredValue(query.trim().toLowerCase());
  const shown = (list ?? []).filter((p) => !q || p.name.toLowerCase().includes(q) || p.license.toLowerCase().includes(q));
  if (!list)
    return (
      <button type="button" className="button secondary" onClick={() => void import("../../generated/licenses.json").then((m) => setList(m.default as License[]))}>
        {t("Show open-source licenses")}
      </button>
    );
  return (
    <div className="oss">
      <input
        type="search"
        className="field"
        placeholder={t("Search packages or licenses")}
        aria-label={t("Search packages or licenses")}
        value={query}
        onChange={(e) => setQuery(e.target.value)}
      />
      <p className="muted-text">
        {shown.length} {t("of")} {list.length} {t("packages")}
      </p>
      <ul className="oss-list">
        {shown.slice(0, 400).map((p) => (
          <li key={`${p.kind}:${p.name}`}>
            <span>{p.name}</span>
            <small>{p.version}</small>
            <em>{p.license}</em>
          </li>
        ))}
      </ul>
    </div>
  );
}

/** Version, ownership and terms, the people behind R9 CLOUD, and the open-source credits. */
export function AboutPanel({ isOwner, supportEmail }: { isOwner: boolean; supportEmail?: string }) {
  const u = useUpdates();
  const [introAlways, setIntroAlways] = useState(() => readFlag(INTRO_ALWAYS));
  useEffect(() => {
    try {
      localStorage.setItem(INTRO_ALWAYS, introAlways ? "1" : "0");
    } catch {
      /* storage unavailable */
    }
  }, [introAlways]);
  return (
    <div className="settings-panel">
      <section className="about-hero">
        <img src={brand.logo} alt="R9 CLOUD" draggable={false} />
        <div>
          <p className="about-version">
            {t("Version")} {u.current || __APP_VERSION__}
            <span>{t(u.channel === "beta" ? "Beta" : "Stable")}</span>
          </p>
          <p className="about-copy">
            {COPYRIGHT}. {t("All rights reserved.")}
          </p>
        </div>
      </section>

      <Panel icon={<Scale size={20} />} title="Ownership and terms" subtitle="Who owns R9 CLOUD and what you may do with it.">
        <ul className="about-terms">
          <li>{t("R9 CLOUD, its name, logo, design and code belong to R9CLUB RADIO.")}</li>
          <li>{t("Sounds you download are licensed to you for your own music. You may not resell, share or upload them as they are.")}</li>
          <li>{t("Copying, reverse engineering or redistributing the app is not allowed without written permission from R9CLUB RADIO.")}</li>
          <li>{t("Third-party software inside the app keeps its own license, listed below.")}</li>
        </ul>
      </Panel>

      <Panel icon={<Users size={20} />} title="R9CLUB" subtitle="The people behind R9 CLOUD.">
        <ul className="about-members">
          {members.map((m) => (
            <li key={m.id} style={{ ["--member" as string]: m.accent }}>
              <img src={m.image} alt="" draggable={false} />
              <span>{m.name}</span>
            </li>
          ))}
        </ul>
      </Panel>

      <Panel icon={<Info size={20} />} title="Intro and support" subtitle="The opening animation and where to get help.">
        <div className="detail-row">
          <span>
            <strong>{t("Play the intro every time")}</strong>
            <small className="muted-text"> {t("Otherwise it plays on first launch and after an update.")}</small>
          </span>
          <GlassSwitch checked={introAlways} onCheckedChange={setIntroAlways} aria-label={t("Play the intro every time")} />
        </div>
        {supportEmail && (
          <div className="detail-row">
            <span>{t("Support email")}</span>
            <strong>{supportEmail}</strong>
          </div>
        )}
        {isOwner && (
          <div className="panel-footer">
            <span className="muted-text">{t("Service settings, AI and the server live in Admin Web.")}</span>
            <GlassButton className="button secondary" lens={false} onClick={() => void openAdminWeb()}>
              <ExternalLink size={15} /> {t("Open Admin Web")}
            </GlassButton>
          </div>
        )}
      </Panel>

      <Panel icon={<Sparkles size={20} />} title="AI in R9-CLOUD" subtitle="What the AI does for you, and how to tell.">
        <ul className="about-ai-list">
          <li>{t("Type a sentence such as \"warm afro house loops 122 bpm in A minor\" and press Enter: the AI turns it into filters you can remove.")}</li>
          <li>{t("Pack descriptions, tags and artists written by the AI carry a small AI mark.")}</li>
          <li>{t("The AI runs on the R9-CLOUD server. Your files and your account details are never sent to it.")}</li>
        </ul>
      </Panel>

      <Panel icon={<Scale size={20} />} title="Open-source software" subtitle="R9 CLOUD is built with these packages, under their own licenses.">
        <OpenSource />
      </Panel>
    </div>
  );
}
