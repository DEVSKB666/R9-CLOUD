import { describe, expect, it } from "vitest";
import { SseParser } from "./sse";

describe("SseParser", () => {
  it("parses frames split across chunks with ids and comments", () => {
    const parser = new SseParser();
    expect(parser.push(": heartbeat\n\nevent: hello\nid: 4\nda")).toEqual([]);
    const frames = parser.push('ta: {"lastId":4}\n\nevent: job.failed\nid: 5\ndata: {"a":1}\n\n');
    expect(frames).toEqual([
      { event: "hello", id: "4", data: '{"lastId":4}' },
      { event: "job.failed", id: "5", data: '{"a":1}' },
    ]);
  });

  it("handles CRLF, multi-line data and keeps the last id", () => {
    const parser = new SseParser();
    const frames = parser.push("id: 9\r\ndata: a\r\ndata: b\r\n\r\ndata: c\r");
    expect(frames).toEqual([{ event: "message", id: "9", data: "a\nb" }]);
    expect(parser.push("\n\n")).toEqual([{ event: "message", id: "9", data: "c" }]);
  });

  it("ignores frames without data", () => {
    const parser = new SseParser();
    expect(parser.push("event: ping\n\n")).toEqual([]);
  });
});
