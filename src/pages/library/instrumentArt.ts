// Realistic artwork per instrument. Loaded as images, not inline SVG: the browser
// draws each file once and every row reuses it, without adding nodes to the page.
import bass from "../../assets/instruments/bass.svg";
import drums from "../../assets/instruments/drums.svg";
import fx from "../../assets/instruments/fx.svg";
import guitar from "../../assets/instruments/guitar.svg";
import keys from "../../assets/instruments/keys.svg";
import other from "../../assets/instruments/other.svg";
import percussion from "../../assets/instruments/percussion.svg";
import synth from "../../assets/instruments/synth.svg";
import vocals from "../../assets/instruments/vocals.svg";

const ART: Record<string, string> = { drums, bass, synth, keys, guitar, vocals, percussion, fx, other };

export const INSTRUMENTS = ["Drums", "Bass", "Synth", "Keys", "Guitar", "Vocals", "Percussion", "FX", "Other"];

export function instrumentArt(instrument: string): string {
  return ART[instrument.toLowerCase()] ?? other;
}
