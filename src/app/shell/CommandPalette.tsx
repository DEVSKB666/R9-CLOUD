import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import {
  AudioLines, FolderOpen, Heart, Music2, Package, Play, RefreshCw, Search, Settings2, ShieldCheck, SlidersHorizontal, Sparkles, Zap,
} from "lucide-react";
import { call, openAdminWeb } from "../../lib/api";
import { t } from "../../lib/i18n";
import type { Workspace } from "../../hooks/useWorkspace";
import type { Page, Sample, SearchResult } from "../../lib/types";

export type Command = {
  id: string;
  label: string;
  hint?: string;
  group: "Actions" | "Go to" | "Packs" | "Sounds" | "Owner";
  icon: ReactNode;
  run: () => void | Promise<void>;
  keywords?: string;
};

/** Subsequence fuzzy score: higher is better, -1 means no match. */
export function fuzzyScore(query: string, text: string): number {
  const q = query.toLowerCase().trim();
  const s = text.toLowerCase();
  if (!q) return 0;
  if (s.includes(q)) return 100 - s.indexOf(q) - (s.length - q.length) * 0.01;
  let score = 0;
  let last = -1;
  for (const ch of q) {
    if (ch === " ") continue;
    const at = s.indexOf(ch, last + 1);
    if (at < 0) return -1;
    score += at === last + 1 ? 3 : 1;
    last = at;
  }
  return score;
}

/** ⌘K / Ctrl+K: jump anywhere, run actions, find and play sounds from the keyboard. */
export function CommandPalette({ w, open, onClose, onSignIn }: { w: Workspace; open: boolean; onClose: () => void; onSignIn: () => void }) {
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const [sounds, setSounds] = useState<Sample[]>([]);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open) {
      setQuery("");
      setActive(0);
      setTimeout(() => input.current?.focus(), 0);
    }
  }, [open]);

  // Live sound results (debounced) from the local catalog.
  useEffect(() => {
    if (!open || query.trim().length < 2) {
      setSounds([]);
      return;
    }
    const timer = setTimeout(() => {
      call<SearchResult>("library_search", { query: { text: query.trim(), offset: 0, limit: 6 } })
        .then((r) => setSounds(r.samples ?? []))
        .catch(() => setSounds([]));
    }, 120);
    return () => clearTimeout(timer);
  }, [query, open]);

  const commands = useMemo<Command[]>(() => {
    const go = (page: Page, label: string, icon: ReactNode, keywords = ""): Command => ({
      id: `go:${page}`, label, group: "Go to", icon, keywords, run: () => w.navigate(page),
    });
    const list: Command[] = [
      { id: "sync", label: "Sync library", group: "Actions", icon: <RefreshCw size={16} />, keywords: "refresh update", run: () => void w.sync() },
      go("library", "All sounds", <AudioLines size={16} />, "library samples"),
      go("favorites", "Favorites", <Heart size={16} />, "liked saved"),
      go("packs", "Sample packs", <Package size={16} />, "collections"),
      go("projects", "Project Library", <FolderOpen size={16} />, "flp fl studio projects"),
      go("artists", "Artists", <Sparkles size={16} />, "artist collections style"),
      go("presets", "Presets", <SlidersHorizontal size={16} />, "synth patches"),
      go("midi", "MIDI", <Music2 size={16} />, "melodies chords"),
      go("settings", "Settings", <Settings2 size={16} />, "preferences theme language cache storage"),
    ];
    if (!w.session.authenticated)
      list.push({ id: "signin", label: "Sign in", group: "Actions", icon: <Zap size={16} />, keywords: "login google account", run: onSignIn });
    if (w.session.role === "owner") {
      // Management moved to the Admin Web; the desktop only opens it.
      list.push({
        id: "admin-web", label: "Open Admin Web", group: "Owner", icon: <ShieldCheck size={16} />, keywords: "admin manage owner console jobs users",
        run: () => void openAdminWeb().catch((error) => w.notify(String(error), true)),
      });
    }
    for (const pack of w.packs.slice(0, 400))
      list.push({ id: `pack:${pack.id}`, label: pack.name, hint: `${pack.count} ${t("sounds")}`, group: "Packs", icon: <Package size={16} />, run: () => w.openPack(pack.id) });
    return list;
  }, [w, onSignIn]);

  const results = useMemo(() => {
    const q = query.trim();
    const scored = commands
      .map((c) => ({ c, score: q ? Math.max(fuzzyScore(q, t(c.label)), fuzzyScore(q, c.label), c.keywords ? fuzzyScore(q, c.keywords) - 5 : -1) : c.group === "Packs" ? -1 : 0 }))
      .filter((r) => r.score >= 0)
      .sort((a, b) => b.score - a.score)
      .slice(0, 12)
      .map((r) => r.c);
    const soundCommands: Command[] = sounds.map((s) => ({
      id: `sound:${s.id}`, label: s.name, hint: s.pack, group: "Sounds", icon: <Play size={16} />, run: () => { w.choose(s); void w.play(s); },
    }));
    return [...soundCommands, ...scored];
  }, [commands, sounds, query, w]);

  useEffect(() => setActive(0), [query]);
  if (!open) return null;

  const runAt = (index: number) => {
    const command = results[index];
    if (!command) return;
    onClose();
    void command.run();
  };
  let lastGroup = "";
  return (
    <div className="palette-backdrop" onMouseDown={onClose}>
      <div className="palette" role="dialog" aria-modal="true" aria-label={t("Command palette")} onMouseDown={(e) => e.stopPropagation()}>
        <div className="palette-input">
          <Search size={18} />
          <input
            ref={input}
            value={query}
            placeholder={t("Search sounds, packs, pages and actions…")}
            aria-label={t("Command palette")}
            aria-controls="palette-list"
            aria-activedescendant={results[active] ? `palette-${active}` : undefined}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "ArrowDown") { e.preventDefault(); setActive((a) => Math.min(results.length - 1, a + 1)); }
              else if (e.key === "ArrowUp") { e.preventDefault(); setActive((a) => Math.max(0, a - 1)); }
              else if (e.key === "Enter") { e.preventDefault(); runAt(active); }
              else if (e.key === "Escape") { e.preventDefault(); onClose(); }
            }}
          />
          <kbd>esc</kbd>
        </div>
        <ul id="palette-list" role="listbox" className="palette-list">
          {results.map((c, i) => {
            const header = c.group !== lastGroup ? <li className="palette-group" role="presentation">{t(c.group)}</li> : null;
            lastGroup = c.group;
            return [
              header,
              <li
                key={c.id}
                id={`palette-${i}`}
                role="option"
                aria-selected={i === active}
                className="palette-item"
                onMouseEnter={() => setActive(i)}
                onClick={() => runAt(i)}
              >
                {c.icon}
                <span>{c.group === "Packs" || c.group === "Sounds" ? c.label : t(c.label)}</span>
                {c.hint && <small>{c.hint}</small>}
              </li>,
            ];
          })}
          {!results.length && <li className="palette-empty">{t("No matches")}</li>}
        </ul>
        <footer className="palette-footer">↑↓ {t("move")} · ↵ {t("open / play")} · esc {t("close")}</footer>
      </div>
    </div>
  );
}
