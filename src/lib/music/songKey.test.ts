import { describe, expect, it } from "vitest";
import { MEASURED, coreTitle, readBpm, readClaim, readKey, siteOf, weighBpm, weighKey, type Claim, type SongPage } from "./songKey";
import { keyLabel } from "./theory";

const key = (text: string) => {
  const found = readKey(text);
  return found ? keyLabel(found) : null;
};
const page = (url: string, title: string, text: string): SongPage => ({ ref: `page:1.${url.length}`, title, url, snippet: "", text });

describe("readKey", () => {
  it("reads the ways pages state a key", () => {
    expect(key("Blinding Lights is written in the key of F minor")).toBe("F minor");
    expect(key("The song is in C♯/D♭ Major with a Camelot of 3B")).toBe("Db major");
    expect(key("a track in C-sharp minor")).toBe("C# minor");
    expect(key("runs at 171 BPM with a C♯/D♭ key and a major mode")).toBe("Db major");
    expect(key("Key C♯/D♭ Mode Major BPM 171")).toBe("Db major");
    expect(key("Key | C♯/D♭ | Mode | minor")).toBe("C# minor");
    expect(key("| Key | F |\n| Mode | Minor |")).toBe("F minor");
    expect(key("Key: Fm Tempo: 171")).toBe("F minor");
    expect(key("เพลงนี้อยู่ในคีย์ Bbm จังหวะ 90")).toBe("Bb minor");
    expect(key("คีย์ G ไมเนอร์")).toBe("G minor");
    expect(key("E-flat major")).toBe("Eb major");
    expect(key("Camelot: 4A, energy 73")).toBe("F minor");
  });

  it("does not take an article or a bare letter for a key", () => {
    expect(key("It became a major hit. A major label signed them")).toBeNull();
    expect(key("A major hit written in the key of G minor")).toBe("G minor");
    expect(key("in the key of A major label")).toBe("A major");
    expect(key("Key: C")).toBeNull();
    expect(key("Apartment 8B on the left")).toBeNull();
    expect(key("Be major, see minor")).toBeNull();
  });
});

describe("readBpm", () => {
  it("reads the ways pages state a tempo", () => {
    expect(readBpm("a tempo of 171 beats per minute")).toBe(171);
    expect(readBpm("BPM: 128")).toBe(128);
    expect(readBpm("171 BPM (or 86)")).toBe(171);
    expect(readBpm("Tempo is around 92.5")).toBe(92.5);
    expect(readBpm("จังหวะ 140 BPM")).toBe(140);
  });

  it("ignores numbers that cannot be a tempo", () => {
    expect(readBpm("released in 2019, 3:20 long")).toBeNull();
    expect(readBpm("BPM: 999")).toBeNull();
    expect(readBpm("tempo 12")).toBeNull();
  });
});

describe("readClaim", () => {
  const ask = (p: SongPage) => readClaim(p, "Blinding Lights", "The Weeknd");

  it("takes only pages about this song by this artist", () => {
    expect(ask(page("https://tunebat.com/x", "Key & BPM for Blinding Lights by The Weeknd", "Key: C♯/D♭ Major. 171 BPM"))).toMatchObject({ site: "tunebat.com", kind: "database", bpm: 171 });
    expect(ask(page("https://tunebat.com/x", "Key & BPM for Save Your Tears by The Weeknd", "C major, 118 BPM"))).toBeNull();
    expect(ask(page("https://a.com/x", "Blinding Lights - Some Tribute Band", "C major, 118 BPM"))).toBeNull();
    expect(ask(page("https://a.com/x", "Blinding Lights by The Weeknd", "No facts here"))).toBeNull();
  });

  it("leaves out other recordings, unless one of them was asked for", () => {
    const remix = page("https://a.com/x", "Blinding Lights (Slowed + Reverb) - The Weeknd", "D minor, 140 BPM");
    expect(ask(remix)).toBeNull();
    expect(readClaim(remix, "Blinding Lights (Slowed)", "The Weeknd")).toMatchObject({ bpm: 140 });
  });

  it("reads only the words next to the title in a list", () => {
    const list = page("https://blog.com/x", "The Weeknd songs by key", "Starboy - A minor, 186 BPM. " + "x ".repeat(150) + "Blinding Lights - F minor, 171 BPM. Save Your Tears - C major");
    expect(ask(list)).toMatchObject({ bpm: 171, kind: "page" });
    expect(keyLabel(ask(list)!.key!)).toBe("F minor");
  });

  it("never takes the next song's key in a list", () => {
    expect(ask(page("https://blog.com/x", "Songs by key", "F minor\nBlinding Lights - The Weeknd\nG minor\nAnother Song - Someone"))).toBeNull();
  });

  it("ignores what is written around a title", () => {
    expect(coreTitle("Blinding Lights (feat. ROSALÍA) - Remix")).toBe("Blinding Lights");
    expect(coreTitle("Bohemian Rhapsody - Remastered 2011")).toBe("Bohemian Rhapsody");
    expect(coreTitle("(I Can't Get No) Satisfaction")).toBe("Satisfaction");
    expect(coreTitle("(((())))")).not.toBe("");
    expect(siteOf("https://www.musicnotes.com/sheet/1")).toBe("musicnotes.com");
    expect(siteOf("https://en.wikipedia.org/wiki/X")).toBe("wikipedia.org");
    expect(siteOf("https://www.bbc.co.uk/x")).toBe("bbc.co.uk");
    expect(siteOf("https://www.metoffice.gov.uk/x")).toBe("metoffice.gov.uk");
    expect(siteOf("https://spaceplace.nasa.gov/x")).toBe("nasa.gov");
  });
});

describe("weighKey", () => {
  const claim = (site: string, kind: Claim["kind"], text: string, bpm: number | null = null): Claim => ({ ref: `page:1.${site.length}`, site, kind, key: readKey(text), bpm });

  it("counts sites that copy one analysis once", () => {
    // The copies say C# major; the score and this computer's ears say F minor.
    const verdict = weighKey(
      [claim("tunebat.com", "database", "C# major"), claim("songbpm.com", "database", "C# major"), claim("musicstax.com", "database", "Db major"), claim("wikipedia.org", "written", "F minor")],
      { key: "F minor", keyConfidence: 0.8, bpm: 171 },
    )!;
    expect(verdict).toMatchObject({ key: "F minor", camelot: "4A", sure: "high" });
    expect(verdict.by).toEqual(["wikipedia.org", MEASURED]);
    expect(verdict.others).toEqual([{ key: "Db major", camelot: "3B", by: ["tunebat.com", "songbpm.com", "musicstax.com"] }]);
  });

  it("is only as sure as its witnesses", () => {
    expect(weighKey([], { key: "A minor", keyConfidence: 0.9, bpm: null })!.sure).toBe("low");
    expect(weighKey([claim("tunebat.com", "database", "A minor")], null)!.sure).toBe("low");
    expect(weighKey([claim("wikipedia.org", "written", "A minor")], null)!.sure).toBe("medium");
    expect(weighKey([claim("a.com", "page", "A minor"), claim("b.com", "page", "A minor"), claim("c.com", "page", "C major")], null)!.sure).toBe("medium");
    expect(weighKey([claim("a.com", "page", "A minor"), claim("c.com", "page", "C major")], null)!.sure).toBe("low");
  });

  it("says nothing when nobody does", () => {
    expect(weighKey([], null)).toBeNull();
    expect(weighKey([claim("a.com", "page", "no key", 120)], { key: null, bpm: 120 })).toBeNull();
  });

  it("hears one voice per site", () => {
    expect(weighKey([claim("a.com", "page", "A minor"), claim("a.com", "page", "A minor")], null)!.sure).toBe("low");
  });
});

describe("weighBpm", () => {
  const claim = (site: string, kind: Claim["kind"], bpm: number): Claim => ({ ref: "page:1.1", site, kind, key: null, bpm });

  it("agrees within one percent and reports half and double time", () => {
    expect(weighBpm([claim("tunebat.com", "database", 171)], { key: null, bpm: 171.2 }, 171.1)).toMatchObject({ bpm: 171, sure: "high", alsoCounted: null, others: [] });
    expect(weighBpm([claim("a.com", "page", 140), claim("b.com", "page", 140)], { key: null, bpm: 70 }, null)).toMatchObject({ bpm: 140, alsoCounted: 70, sure: "high" });
    expect(weighBpm([claim("a.com", "page", 140)], { key: null, bpm: 70 }, null)).toMatchObject({ alsoCounted: 70, sure: "medium" });
  });

  it("lists a tempo that disagrees", () => {
    expect(weighBpm([claim("a.com", "page", 120)], { key: null, bpm: 128 }, 128)).toMatchObject({ bpm: 128, sure: "medium", others: [{ bpm: 120, by: ["a.com"] }] });
    expect(weighBpm([], null, null)).toBeNull();
    expect(weighBpm([], null, 0)).toBeNull();
  });
});
