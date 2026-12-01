import { act, render,screen } from "@testing-library/react";
import { afterEach, expect,it,vi } from "vitest";
import { ImportProgressView,SourceImportProgress,type ImportSnapshot } from "./SourceImportProgress";
import { remote } from "../../lib/api";
vi.mock("../../lib/api",async original=>({...await original<typeof import("../../lib/api")>(),remote:vi.fn(),isUiPreview:false}));
const data=(done=17,total:number|null=24):ImportSnapshot=>({checkedAt:1,roots:[{id:"root",name:"Library",enabled:true,phase:total===null?"discovering":done===total?"complete":"publishing",known:total!==null,total,discovered:24,completed:done,pending:24-done,errors:0,foldersDone:3,foldersDiscovered:6,unknownArchives:0,ignoredArchives:0,packs:[{id:"oliver",name:"Oliver Power Tools II",kind:"folder",total,completed:done,known:total!==null,errors:0}]}]});
afterEach(()=>{vi.useRealTimers();});
it("uses acknowledged counts and never rounds incomplete work to 100 percent",()=>{
 render(<ImportProgressView snapshot={data(9999,10000)} refresh={vi.fn()}/>);
 const meter=screen.getByRole("progressbar",{name:"ความคืบหน้าการตรวจสอบและนำเข้า"});
 expect(meter.getAttribute("aria-valuenow")).toBe("9999");expect(meter.getAttribute("aria-valuemax")).toBe("10000");
 expect(screen.getAllByText("99.9%").length).toBeGreaterThan(0);expect(screen.queryByText("100%")).toBeNull();
 expect(screen.getByText("Oliver Power Tools II")).toBeTruthy();
});
it("keeps discovery indeterminate rather than inventing an unknown denominator",()=>{
 render(<ImportProgressView snapshot={data(17,null)} refresh={vi.fn()}/>);
 expect(screen.getByRole("progressbar",{name:"ความคืบหน้าการตรวจสอบและนำเข้า"}).hasAttribute("aria-valuenow")).toBe(false);
 expect(screen.getByText(/จะแสดงเปอร์เซ็นต์เมื่อทราบยอดทั้งหมด/)).toBeTruthy();expect(screen.queryByText("100%")).toBeNull();
});
it("retains the last snapshot and labels connection failures instead of pretending to be live",()=>{
 render(<ImportProgressView snapshot={data()} error="Offline" receivedAt={1} refresh={vi.fn()}/>);
 expect(screen.getByText("รอเชื่อมต่อ")).toBeTruthy();expect(screen.getByText(/แสดงค่าล่าสุดที่ได้รับ/)).toBeTruthy();
 expect(screen.getByRole("progressbar",{name:"ความคืบหน้าการตรวจสอบและนำเข้า"}).getAttribute("aria-valuenow")).toBe("17");
});
it("shows completion only when the server declares the work complete",()=>{
 render(<ImportProgressView snapshot={data(24,24)} refresh={vi.fn()}/>);
 expect(screen.getByRole("status").textContent).toContain("นำเข้ารายการครบแล้ว");expect(screen.getAllByText("100%").length).toBeGreaterThan(0);
});
it("polls serially and stops scheduling after unmount",async()=>{
 vi.useFakeTimers();vi.spyOn(document,"visibilityState","get").mockReturnValue("visible");
 let resolve!:(value:ImportSnapshot)=>void;
 const progress=vi.fn().mockReturnValueOnce(new Promise(r=>{resolve=r as typeof resolve;})).mockResolvedValue(data(20));
 vi.mocked(remote).mockImplementation((_method,path)=>path.endsWith("/progress")?progress():Promise.resolve({}));
 const view=render(<SourceImportProgress/>);expect(progress).toHaveBeenCalledTimes(1);
 await act(async()=>{await vi.advanceTimersByTimeAsync(5000);});expect(progress).toHaveBeenCalledTimes(1);
 await act(async()=>{resolve(data());await Promise.resolve();});
 await act(async()=>{await vi.advanceTimersByTimeAsync(2500);});expect(progress).toHaveBeenCalledTimes(2);
 const calls=vi.mocked(remote).mock.calls.length;
 view.unmount();await act(async()=>{await vi.advanceTimersByTimeAsync(15000);});expect(remote).toHaveBeenCalledTimes(calls);
});

it("keeps a good snapshot visible through one transient request failure",async()=>{
 vi.useFakeTimers();vi.spyOn(document,"visibilityState","get").mockReturnValue("visible");
 const progress=vi.fn().mockResolvedValueOnce(data()).mockRejectedValueOnce(new Error("Temporary timeout")).mockResolvedValue(data(20));
 vi.mocked(remote).mockImplementation((_method,path)=>path.endsWith("/progress")?progress():Promise.resolve({}));
 const view=render(<SourceImportProgress/>);await act(async()=>{await Promise.resolve();});
 await act(async()=>{await vi.advanceTimersByTimeAsync(2500);});
 expect(screen.queryByText(/อัปเดตสถานะไม่ได้/)).toBeNull();expect(screen.getByRole("progressbar",{name:"ความคืบหน้าการตรวจสอบและนำเข้า"}).getAttribute("aria-valuenow")).toBe("17");
 await act(async()=>{await vi.advanceTimersByTimeAsync(5000);});
 expect(screen.getByRole("progressbar",{name:"ความคืบหน้าการตรวจสอบและนำเข้า"}).getAttribute("aria-valuenow")).toBe("20");view.unmount();
});

it("identifies an expired session separately from a disconnected server",()=>{
 render(<ImportProgressView snapshot={data()} error="Sign in to continue" refresh={vi.fn()}/>);
 expect(screen.getByText("เข้าสู่ระบบใหม่")).toBeTruthy();expect(screen.getByText(/เซสชันหมดอายุ/)).toBeTruthy();expect(screen.queryByText("รอเชื่อมต่อ")).toBeNull();
});
