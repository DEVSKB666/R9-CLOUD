import { useCallback, useEffect, useState } from "react";
import { ImagePlus, Plus, Save, Trash2, X } from "lucide-react";
import { call, remote, errorMessage, isUiPreview } from "../../lib/api";
import type { Sample } from "../../lib/types";
import { t } from "../../lib/i18n";
import type { Artist } from "../artists/Artists";

type PackRow = { id: string; title: string; sounds: number };
type Draft = Omit<Artist, "dna"> & { published: boolean; sortOrder: number; research?: string };

function toBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).split(",")[1] ?? "");
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(file);
  });
}

/** Search the library and pick the sounds that define a page's style. */
function ReferencePicker({ ids, onChange }: { ids: string[]; onChange: (ids: string[]) => void }) {
  const [text, setText] = useState("");
  const [results, setResults] = useState<Sample[]>([]);
  const [picked, setPicked] = useState<Sample[]>([]);
  useEffect(() => {
    call<Sample[]>("samples_by_ids", { ids }).then(setPicked).catch(() => setPicked([]));
  }, [ids]);
  useEffect(() => {
    if (text.trim().length < 2) { setResults([]); return; }
    const timer = window.setTimeout(() => {
      call<{ samples: Sample[] }>("library_search", { query: { text, offset: 0, limit: 8 } })
        .then((r) => setResults(r.samples.filter((s) => s.source === "cloud")))
        .catch(() => setResults([]));
    }, 200);
    return () => window.clearTimeout(timer);
  }, [text]);
  return (
    <div className="form-field artist-research">
      {t("Reference sounds (define the style; used to find matching packs)")}
      <span className="artist-dna-tags">
        {picked.map((s) => (
          <em key={s.id}>{s.name} <button type="button" className="icon-button" aria-label={`${t("Remove")} ${s.name}`} onClick={() => onChange(ids.filter((id) => id !== s.id))}><X size={12} /></button></em>
        ))}
      </span>
      <input value={text} placeholder={t("Search sounds…")} onChange={(e) => setText(e.target.value)} disabled={ids.length >= 12} />
      {results.length > 0 && (
        <ul className="artist-admin-list">
          {results.filter((s) => !ids.includes(s.id)).map((s) => (
            <li key={s.id}><button type="button" onClick={() => { onChange([...ids, s.id]); setText(""); }}><strong>{s.name}</strong><small>{s.pack}</small></button></li>
          ))}
        </ul>
      )}
    </div>
  );
}

const empty = (): Draft => ({
  slug: "",
  name: "",
  kind: "inspired",
  tagline: "",
  genres: [],
  palette: ["#FFB23F", "#7CF0D6", "#8B7BFF"],
  heroImage: "",
  packIds: [],
  signatureIds: [],
  bio: "",
  links: [],
  images: [],
  referenceIds: [],
  research: "",
  published: false,
  sortOrder: 0,
});

export function slugify(name: string) {
  return name.toLowerCase().normalize("NFKD").replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 48);
}

/** Owner console → Artists & collections: create, edit, publish pages. */
export function ArtistAdmin({ notify }: { notify: (message: string, error?: boolean) => void }) {
  const [artists, setArtists] = useState<Draft[]>([]);
  const [packs, setPacks] = useState<PackRow[]>([]);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [busy, setBusy] = useState(false);
  const load = useCallback(async () => {
    try {
      const [a, p] = await Promise.all([
        remote<{ artists: Draft[] }>("GET", "/v1/admin/artists"),
        remote<{ packs: PackRow[] }>("GET", "/v1/admin/pack-management"),
      ]);
      setArtists(a.artists);
      setPacks(p.packs);
    } catch (e) {
      notify(errorMessage(e), true);
    }
  }, [notify]);
  useEffect(() => { void load(); }, [load]);

  const save = async () => {
    if (!draft) return;
    setBusy(true);
    try {
      const slug = draft.slug || slugify(draft.name);
      await remote("PUT", `/v1/admin/artists/${slug}`, {
        name: draft.name,
        kind: draft.kind,
        tagline: draft.tagline,
        bio: draft.kind === "official" ? draft.bio : "",
        genres: draft.genres,
        palette: draft.palette,
        heroImage: draft.kind === "official" ? draft.heroImage : "",
        links: draft.kind === "official" ? draft.links : [],
        packIds: draft.packIds,
        signatureIds: draft.signatureIds,
        images: draft.kind === "official" ? draft.images ?? [] : [],
        referenceIds: draft.referenceIds ?? [],
        research: draft.research ?? "",
        published: draft.published,
        sortOrder: draft.sortOrder,
      });
      notify(t("Artist page saved."));
      setDraft(null);
      await load();
    } catch (e) {
      notify(errorMessage(e), true);
    } finally {
      setBusy(false);
    }
  };

  const set = (patch: Partial<Draft>) => setDraft((d) => (d ? { ...d, ...patch } : d));
  const saved = !!draft && artists.some((a) => a.slug === (draft.slug || slugify(draft.name)) && a.kind === "official");
  const addPhoto = async (file: File) => {
    if (!draft) return;
    if (file.size > 12 * 1024 * 1024) { notify(t("Photo exceeds 12 MB"), true); return; }
    setBusy(true);
    try {
      const slug = draft.slug || slugify(draft.name);
      const r = await remote<{ images: string[] }>("POST", `/v1/admin/artists/${slug}/images`, { data: await toBase64(file) });
      set({ images: r.images });
      notify(t("Photo added."));
    } catch (e) {
      notify(errorMessage(e), true);
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="artist-admin">
      <div className="owner-section-title">
        <div>
          <h2>{t("Artists & collections")}</h2>
          <p>{t("Official pages need the artist's permission for their name, photo and bio. Style collections use generated artwork only.")}</p>
        </div>
        <button className="button primary" type="button" disabled={isUiPreview} onClick={() => setDraft(empty())}>
          <Plus size={16} />{t("New page")}
        </button>
      </div>
      <ul className="artist-admin-list">
        {artists.map((a) => (
          <li key={a.slug}>
            <button type="button" onClick={() => setDraft({ ...empty(), ...a })}>
              <strong>{a.name}</strong>
              <small>{t(a.kind === "official" ? "Artist" : "Sound collection")} · {a.packIds.length} {t("packs")} · {t(a.published ? "Published" : "Draft")}</small>
            </button>
            <button
              type="button"
              className="icon-button"
              aria-label={`${t("Delete")} ${a.name}`}
              onClick={async () => {
                try { await remote("DELETE", `/v1/admin/artists/${a.slug}`); await load(); }
                catch (e) { notify(errorMessage(e), true); }
              }}
            >
              <Trash2 size={15} />
            </button>
          </li>
        ))}
        {!artists.length && <li className="similar-note">{t("No artist pages yet")}</li>}
      </ul>
      {draft && (
        <form className="panel artist-form" onSubmit={(e) => { e.preventDefault(); void save(); }}>
          <div className="form-grid">
            <label className="form-field">{t("Name")}
              <input value={draft.name} maxLength={80} required onChange={(e) => set({ name: e.target.value })} />
            </label>
            <label className="form-field">{t("Page address")}
              <input value={draft.slug || slugify(draft.name)} onChange={(e) => set({ slug: slugify(e.target.value) })} />
            </label>
            <label className="form-field">{t("Type")}
              <select value={draft.kind} onChange={(e) => set({ kind: e.target.value as Draft["kind"] })}>
                <option value="inspired">{t("Sound collection (style, generated art)")}</option>
                <option value="official">{t("Official artist page (with permission)")}</option>
              </select>
            </label>
            <label className="form-field">{t("Tagline")}
              <input value={draft.tagline} maxLength={140} onChange={(e) => set({ tagline: e.target.value })} />
            </label>
            <label className="form-field">{t("Genres (comma separated)")}
              <input value={draft.genres.join(", ")} onChange={(e) => set({ genres: e.target.value.split(",").map((g) => g.trim()).filter(Boolean) })} />
            </label>
            <div className="form-field">{t("Colours")}
              <span className="artist-colors">
                {draft.palette.map((c, i) => (
                  <input key={i} type="color" value={c} aria-label={`${t("Colour")} ${i + 1}`}
                    onChange={(e) => set({ palette: draft.palette.map((p, j) => (j === i ? e.target.value.toUpperCase() : p)) })} />
                ))}
              </span>
            </div>
          </div>
          {draft.kind === "official" && (
            <div className="form-grid">
              <div className="form-field artist-research">{t("Photos (you need the artist's permission)")}
                <div className="artist-photos">
                  {(draft.images ?? []).map((url) => (
                    <figure key={url}>
                      <img src={url.replace(/\.jpg$/, "-1200.jpg")} alt="" />
                      <button type="button" className="icon-button" aria-label={t("Remove photo")} onClick={() => set({ images: (draft.images ?? []).filter((u) => u !== url) })}><X size={12} /></button>
                    </figure>
                  ))}
                  {saved ? (
                    <label className="button secondary">
                      <ImagePlus size={16} />{t("Add photo")}
                      <input type="file" accept="image/jpeg,image/png,image/webp" hidden disabled={busy || (draft.images?.length ?? 0) >= 8}
                        onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ""; if (f) void addPhoto(f); }} />
                    </label>
                  ) : (
                    <small className="similar-note">{t("Save the page as official first, then add photos.")}</small>
                  )}
                </div>
              </div>
              <label className="form-field">{t("Links (one per line, https)")}
                <textarea rows={2} value={(draft.links ?? []).join("\n")} onChange={(e) => set({ links: e.target.value.split("\n").map((l) => l.trim()).filter(Boolean) })} />
              </label>
              <label className="form-field artist-bio">{t("Bio")}
                <textarea rows={4} maxLength={2000} value={draft.bio ?? ""} onChange={(e) => set({ bio: e.target.value })} />
              </label>
            </div>
          )}
          <ReferencePicker ids={draft.referenceIds ?? []} onChange={(ids) => set({ referenceIds: ids })} />
          <label className="form-field artist-research">{t("Research notes (owner only, with sources)")}
            <textarea rows={5} maxLength={8000} value={draft.research ?? ""} onChange={(e) => set({ research: e.target.value })} />
          </label>
          <fieldset className="artist-packs">
            <legend>{t("Packs on this page")}</legend>
            {packs.map((p) => (
              <label key={p.id} className="check-field">
                <input type="checkbox" checked={draft.packIds.includes(p.id)}
                  onChange={(e) => set({ packIds: e.target.checked ? [...draft.packIds, p.id] : draft.packIds.filter((id) => id !== p.id) })} />
                {p.title} <small>{p.sounds}</small>
              </label>
            ))}
          </fieldset>
          <label className="check-field">
            <input type="checkbox" checked={draft.published} onChange={(e) => set({ published: e.target.checked })} />
            {t("Published (visible in the app)")}
          </label>
          <div className="panel-footer">
            <button type="button" className="button secondary" onClick={() => setDraft(null)}>{t("Cancel")}</button>
            <button type="submit" className="button primary" disabled={busy || !draft.name.trim()}><Save size={16} />{t("Save page")}</button>
          </div>
        </form>
      )}
    </section>
  );
}
