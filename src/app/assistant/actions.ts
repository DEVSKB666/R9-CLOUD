/**
 * Actions the assistant offers, run only when the user presses the button on
 * the card. Each takes its targets from the conversation's store: an id the
 * model made up has nothing behind it, so it cannot reach anything.
 */
import { call, remote } from "../../lib/api";
import { t } from "../../lib/i18n";
import type { Progression } from "../../lib/music/progression";
import type { Sample } from "../../lib/types";
import type { Workspace } from "../../hooks/useWorkspace";
import { buildOptions } from "../../pages/stems/useStems";
import { startStems } from "../../pages/stems/stemsJob";
import { keepPicture } from "./chat";
import type { SkillCall, Store } from "./skills";

export interface ActionContext {
  w: Workspace;
  prepare: (s: Sample) => Promise<void>;
  store: Store;
  files: Map<string, string>;
}
/** What happened, for the card: a line of text, and the pictures made. */
export interface ActionResult {
  note: string;
  pictures?: string[];
}

const refs = (v: unknown) => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : typeof v === "string" ? [v] : []);

/** What the button does, in the words it shows. */
export function actionTitle(c: SkillCall, store: Store): string {
  const sounds = refs(c.args.sounds).filter((r) => store.sounds.has(r)).length;
  switch (c.name) {
    case "favorite": return `${t("Add to favorites")} (${sounds})`;
    case "prepare_sound": return `${t("Prepare originals")} (${sounds})`;
    case "download_song": return t("Download song");
    case "send_chords_to_fl": return t("Put in FL");
    case "split_stems": return t("Split stems");
    case "make_image": return t("Make the picture");
    default: return c.name;
  }
}

/** Run a confirmed action. */
export async function runAction(c: SkillCall, ctx: ActionContext): Promise<ActionResult> {
  const { store } = ctx;
  if (c.name === "favorite" || c.name === "prepare_sound") {
    const sounds = refs(c.args.sounds).map((r) => store.sounds.get(r)).filter((s): s is Sample => !!s);
    if (!sounds.length) throw new Error(t("Those sounds are not in this conversation"));
    for (const s of sounds) {
      if (c.name === "favorite") {
        if (!s.favorite) await ctx.w.favorite(s);
      } else await ctx.prepare(s);
    }
    return { note: `${t(c.name === "favorite" ? "Added to favorites" : "Preparing")}: ${sounds.length}` };
  }
  if (c.name === "download_song") {
    const song = store.items.get(String(c.args.song)) as Record<string, unknown> | undefined;
    if (!song?.link) throw new Error(t("That song is not in this conversation"));
    const result = { id: String(song.id), title: String(song.title ?? ""), artist: String(song.artist ?? ""), album: song.album ?? null, duration_secs: song.seconds ?? null, thumbnail: song.cover ?? null, url: String(song.link), service: "deezer", live: false };
    await call("downloader_enqueue", { result, quality: typeof c.args.quality === "string" ? c.args.quality : "lossless" });
    return { note: t("Added to Downloads") };
  }
  if (c.name === "send_chords_to_fl") {
    const item = store.items.get(String(c.args.chords)) as { kind: string; progression?: Progression; chords?: string[] } | undefined;
    const p = item?.progression;
    if (!p) throw new Error(t("Make the chords first, then put them in FL"));
    const reply = await call<{ ok: boolean; message?: string; pattern_name?: string }>("fl_link_import", {
      request: { name: `${p.key} ${p.style}`, chords: p.forFl, bass: c.args.withBass === true, bass_channel: null, tempo: null, notes: [], bass_notes: [] },
    });
    if (!reply.ok) throw new Error(reply.message || t("FL Studio did not take the chords."));
    return { note: `${t("Put in FL")}: ${reply.pattern_name ?? ""}` };
  }
  if (c.name === "split_stems") {
    const path = ctx.files.get(String(c.args.file));
    if (!path) throw new Error(t("Drop the file on the assistant first"));
    await startStems(path, buildOptions(["vocals", "drums", "bass"], "track", false));
    ctx.w.navigate("stems");
    return { note: t("Splitting: follow it on the Stems page") };
  }
  if (c.name === "make_image") {
    const prompt = typeof c.args.prompt === "string" ? c.args.prompt : "";
    if (!prompt) throw new Error(t("Describe the picture first"));
    const made = await remote<{ images: { src: string }[] }>("POST", "/v1/ai/image", { prompt, size: typeof c.args.size === "string" ? c.args.size : undefined });
    const pictures: string[] = [];
    for (const { src } of made.images) pictures.push(await keepPicture(src));
    return { note: t("Picture made"), pictures };
  }
  throw new Error(t("This action is not available"));
}
