import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { ArchiveInspector } from "./ArchiveInspector";
import { remote } from "../../lib/api";
vi.mock("../../lib/api", async original => ({ ...await original<typeof import("../../lib/api")>(), remote: vi.fn(), isUiPreview: false }));
const root = { id: "root_main", name: "R9-CLOUD" };
const archives = {
  rootId: "root_main",
  archives: [
    { id: "zip_ok", name: "Brighter Days.zip", path: "R9-CLOUD/Brighter Days.zip", size: 1048576, modifiedTime: "2026-11-12T04:00:00Z", state: "complete", attempts: 0, error: "", reason: "", extractionState: null, extractionError: null, imported: 12, sampleEntries: ["Drums/kick.wav"] },
    { id: "zip_bad", name: "AS Patreon Atmos Vol. 2.zip", path: "R9-CLOUD/AS Patreon Atmos Vol. 2.zip", size: 2097152, modifiedTime: "", state: "retry", attempts: 21, error: "Unsafe ZIP path", reason: "ชื่อไฟล์ใน ZIP ใช้ backslash", extractionState: null, extractionError: null, imported: 0, sampleEntries: [] },
  ],
  summary: { total: 2, ready: 1, problems: 1, sounds: 12 },
};
const contents = {
  items: [
    { path: "Drums/kick.wav", bytes: 1024, directory: false, kind: "audio", status: "ready", reason: "", imported: true },
    { path: "../escape.wav", bytes: 512, directory: false, kind: "audio", status: "skipped", reason: "path ไม่ปลอดภัย", imported: false },
  ],
  summary: { total: 2, ready: 1, skipped: 1, imported: 1 },
};
function setup() {
  vi.mocked(remote).mockReset();
  vi.mocked(remote).mockImplementation(async (method, path) => {
    if (method === "GET" && path.endsWith("/archives")) return archives as never;
    if (method === "GET" && path.endsWith("/entries")) return contents as never;
    return {} as never;
  });
}
it("lists every ZIP with its import status and lets the Owner retry a failed one", async () => {
  setup();
  render(<ArchiveInspector root={root} onClose={vi.fn()} notify={vi.fn()} />);
  expect(await screen.findByText("AS Patreon Atmos Vol. 2.zip")).toBeTruthy();
  expect(screen.getByText("Brighter Days.zip")).toBeTruthy();
  expect(screen.getByText("ชื่อไฟล์ใน ZIP ใช้ backslash")).toBeTruthy();
  const user = userEvent.setup();
  await user.click(screen.getByRole("button", { name: /ลองนำเข้าใหม่/ }));
  await waitFor(() => expect(remote).toHaveBeenCalledWith("POST", "/v1/admin/sources/root_main/archives/zip_bad/retry", {}));
});
it("shows what is inside a ZIP when expanded", async () => {
  setup();
  render(<ArchiveInspector root={root} onClose={vi.fn()} notify={vi.fn()} />);
  await screen.findByText("Brighter Days.zip");
  const user = userEvent.setup();
  const buttons = screen.getAllByRole("button", { name: /ดูไฟล์ข้างใน/ });
  await user.click(buttons[0]);
  await waitFor(() => expect(screen.getAllByText("Drums/kick.wav").length).toBeGreaterThan(0));
  const dialog = screen.getByRole("dialog");
  expect(within(dialog).getByText("ในคลัง")).toBeTruthy();
  expect(within(dialog).getByText("../escape.wav")).toBeTruthy();
  expect(remote).toHaveBeenCalledWith("GET", "/v1/admin/sources/root_main/archives/zip_ok/entries");
});

it("shows a load failure without claiming the Drive folder has no ZIPs",async()=>{
 vi.mocked(remote).mockReset();vi.mocked(remote).mockRejectedValue(new Error("Server returned HTTP 404"));
 render(<ArchiveInspector root={root} onClose={vi.fn()} notify={vi.fn()}/>);
 expect(await screen.findByText("โหลดข้อมูล ZIP ไม่สำเร็จ")).toBeTruthy();
 expect(screen.queryByText("ไม่พบ ZIP ในแหล่งเสียงนี้")).toBeNull();
 expect(screen.getAllByText("—")).toHaveLength(4);
});
