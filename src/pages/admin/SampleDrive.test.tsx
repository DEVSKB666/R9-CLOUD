import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { SampleDrive } from "./SampleDrive";
import { remote } from "../../lib/api";
import { t } from "../../lib/i18n";
vi.mock("../../lib/api", async original => ({ ...await original<typeof import("../../lib/api")>(), remote: vi.fn(), isUiPreview: false }));
const pack={id:12,title:"Night Drums",size:"12 MB",url:"https://www.sampledrive.org/night/",download:"http://link99.bid/night",direct:"",category:"Sample Packs"};
const base={packs:[pack],total:1,roots:[{id:"root_main",name:"Library",primary:true}],jobs:[],connected:true};
function setup(data: object=base) { vi.mocked(remote).mockReset(); vi.mocked(remote).mockImplementation(async(method) => (method === "GET" ? data : {}) as never); }
it("queues only the selected pack to the chosen Drive root",async()=>{
 setup(); render(<SampleDrive notify={vi.fn()}/>); const user=userEvent.setup();
 await user.click(await screen.findByRole("button",{name:t("Import to Drive")}));
 const dialog=screen.getByRole("dialog");
 expect((within(dialog).getByRole("combobox") as HTMLSelectElement).value).toBe("root_main");
 await user.click(within(dialog).getByRole("button",{name:t("Start import")}));
 await waitFor(()=>expect(remote).toHaveBeenCalledWith("POST","/v1/admin/sampledrive/import",{postId:12,rootId:"root_main",directUrl:""}));
});
it("offers direct URL recovery on a failed job",async()=>{
 const job={id:"failed",postId:12,rootId:"root_main",title:"Night Drums",state:"failed",phase:"resolve",error:"Host requires a browser",completedFiles:0,totalFiles:0,downloadedBytes:0,totalBytes:0,uploadedBytes:0};
 setup({...base,jobs:[job]}); render(<SampleDrive notify={vi.fn()}/>);const user=userEvent.setup();
 await user.click((await screen.findAllByRole("button",{name:t("Retry import")}))[0]);
 const dialog=screen.getByRole("dialog");
 await user.type(within(dialog).getByRole("textbox",{name:t("Direct ZIP/RAR URL (optional)")}),"https://files.example.com/pack.rar");
 await user.click(within(dialog).getByRole("button",{name:t("Retry import")}));
 await waitFor(()=>expect(remote).toHaveBeenCalledWith("POST","/v1/admin/sampledrive/jobs/failed/retry",{directUrl:"https://files.example.com/pack.rar"}));
});
it("loads another source page only when requested and never queues all discovered packs",async()=>{
 setup();vi.mocked(remote).mockImplementation(async(method)=> (method==="GET"?base:{count:100,nextPage:2,hasMore:true}) as never);
 render(<SampleDrive notify={vi.fn()}/>);const user=userEvent.setup();
 await user.click(screen.getByRole("button",{name:t("Fetch latest packs")}));
 await waitFor(()=>expect(remote).toHaveBeenCalledWith("POST","/v1/admin/sampledrive/sync",{page:1}));
 await user.click(await screen.findByRole("button",{name:new RegExp(t("Fetch more packs"))}));
 await waitFor(()=>expect(remote).toHaveBeenCalledWith("POST","/v1/admin/sampledrive/sync",{page:2}));
 expect(remote).not.toHaveBeenCalledWith("POST","/v1/admin/sampledrive/import",expect.anything());
});
it("accepts original scraper JSON while excluding other categories",async()=>{
 setup();render(<SampleDrive notify={vi.fn()}/>);
 const file=new File([JSON.stringify([pack,{...pack,id:13,category:"Plugins"}])],"packs.json",{type:"application/json"});
 Object.defineProperty(file,"text",{value:async()=>JSON.stringify([pack,{...pack,id:13,category:"Plugins"}])});
 fireEvent.change(screen.getByLabelText(t("Import scraper JSON")),{target:{files:[file]}});
 await waitFor(()=>expect(remote).toHaveBeenCalledWith("POST","/v1/admin/sampledrive/import-json",{packs:[pack]}));
});
