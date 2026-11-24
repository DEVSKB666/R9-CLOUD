import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { PresetDetails } from "./Presets";
import { t } from "../../i18n";
import type { Preset } from "../../types";
const preset:Preset={id:"a".repeat(64),name:"Master Chain",filename:"master.fst",pack:"Night",packId:"pack",tags:[],ready:true,coverAssetId:null,assetKind:"preset",daw:"fl-studio",presetType:"mixer",savedWithFlVersion:"21.2.2.3914",pluginChain:[{slot:0,name:"Pro-Q 3",internalName:"Fruity Wrapper",pluginKind:"external"},{slot:2,name:"Pro-Q 3",internalName:"Fruity Wrapper",pluginKind:"external"}],emptySlots:[1],inspectionStatus:"complete",requiredPlugins:["Pro-Q 3"],cloudState:"available",size:16399,version:"1"};
it("shows repeated FX in slot order, empty slots and the saved-with version without audio controls",()=>{
 render(<PresetDetails preset={preset} preparing={false} onPrepare={vi.fn()} onDrag={vi.fn()} onExport={vi.fn()} onReveal={vi.fn()}/>);expect(screen.getAllByText("Pro-Q 3")).toHaveLength(3);expect(screen.getByText("FL Studio 21.2.2.3914")).toBeTruthy();expect(screen.getByText(`${t("Empty slots")}: 2`)).toBeTruthy();expect(screen.queryByRole("button",{name:t("Play")})).toBeNull();expect(screen.queryByRole("slider")).toBeNull();
});
it("prepares a preset from the keyboard without starting a native mouse drag",async()=>{
 const prepare=vi.fn(),drag=vi.fn();render(<PresetDetails preset={preset} preparing={false} onPrepare={prepare} onDrag={drag} onExport={vi.fn()} onReveal={vi.fn()}/>);const button=screen.getByRole("button",{name:t("Drag to FL Studio")});button.focus();await userEvent.keyboard("{Enter}");expect(prepare).toHaveBeenCalledOnce();expect(drag).not.toHaveBeenCalled();
});
