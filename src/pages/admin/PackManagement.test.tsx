import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { PackManagement } from "./PackManagement";
import { remote } from "../../lib/api";
vi.mock("../../lib/api", async original => ({ ...await original<typeof import("../../lib/api")>(), remote: vi.fn(), isUiPreview: false }));
const active={id:"p1",title:"Night Drums",genre:"Electronic",state:"published",sounds:4,presets:0,tags:[],sources:[]};
const second={...active,id:"p2",title:"Bright Keys",sounds:8};
const legacy={...active,id:"p3",title:"Old Pack",state:"deleted",sounds:20};
function setup(packs= [active]) { vi.mocked(remote).mockReset(); vi.mocked(remote).mockImplementation(async method => (method === "GET" ? {packs} : {}) as never); }
it("opens exactly one centred confirmation popup before deleting a pack",async()=>{
 setup(); render(<PackManagement/>); const user=userEvent.setup();
 await user.click(await screen.findByRole("button",{name:"ลบจากคลัง"}));
 const dialogs=screen.getAllByRole("dialog");
 expect(dialogs).toHaveLength(1);
 expect(dialogs[0].className).toContain("pd-modal");
 expect(within(dialogs[0]).getByText("Night Drums")).toBeTruthy();
 await user.click(within(dialogs[0]).getByRole("button",{name:"ยืนยันลบ"}));
 await waitFor(()=>expect(remote).toHaveBeenCalledWith("POST","/v1/admin/pack-management/p1",{action:"delete"}));
});
it("shows progress and purges every selected pack including legacy deleted ones",async()=>{
 setup([active,second,legacy]); render(<PackManagement/>); const user=userEvent.setup();
 await screen.findByText("Night Drums");
 expect(screen.getByRole("button",{name:"ลบถาวร"})).toBeTruthy();
 await user.click(screen.getByRole("checkbox",{name:"เลือกแพ็กทั้งหมด"}));
 await user.click(screen.getByRole("button",{name:"ลบที่เลือก (3)"}));
 const dialog=screen.getByRole("dialog");
 expect(within(dialog).getByText("3 แพ็ก")).toBeTruthy();
 await user.click(within(dialog).getByRole("button",{name:"ยืนยันลบ 3 แพ็ก"}));
 await waitFor(()=>expect(remote).toHaveBeenCalledWith("POST","/v1/admin/pack-management/p3",{action:"delete"}));
 expect(remote).toHaveBeenCalledWith("POST","/v1/admin/pack-management/p1",{action:"delete"});
 expect(remote).toHaveBeenCalledWith("POST","/v1/admin/pack-management/p2",{action:"delete"});
});
it("lets the Owner cancel without sending any delete request",async()=>{
 setup(); render(<PackManagement/>); const user=userEvent.setup();
 await user.click(await screen.findByRole("button",{name:"ลบจากคลัง"}));
 await user.click(within(screen.getByRole("dialog")).getByRole("button",{name:"ยกเลิก"}));
 expect(screen.queryByRole("dialog")).toBeNull();
 expect(remote).not.toHaveBeenCalledWith("POST",expect.stringContaining("pack-management/"),expect.anything());
});
