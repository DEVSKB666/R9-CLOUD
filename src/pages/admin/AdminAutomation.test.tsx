import { render,screen } from "@testing-library/react";
import { it,expect,vi } from "vitest";
import { AdminAutomation } from "./AdminCatalog";
import { remote } from "../../lib/api";
vi.mock("../../lib/api",async original=>({...await original<typeof import("../../lib/api")>(),remote:vi.fn(),isUiPreview:false}));
it("uses Remote ZIP without loading the retired extraction queue",async()=>{
 vi.mocked(remote).mockResolvedValue({configured:true,connected:true} as never);
 render(<AdminAutomation notify={vi.fn()}/>);
 expect(await screen.findByText(/เชื่อมต่อแล้ว/)).toBeTruthy();
 expect(screen.queryByText("คิวแตกไฟล์ ZIP")).toBeNull();
 expect(remote).not.toHaveBeenCalledWith("GET","/v1/admin/archive-jobs");
});
