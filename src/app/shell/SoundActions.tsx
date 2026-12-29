import { useState, type ReactNode } from "react";
import * as Menu from "@radix-ui/react-dropdown-menu";
import {
  MoreHorizontal,
  Play,
  Download,
  FolderOpen,
  ExternalLink,
  Heart,
  Info,
  MessageCircle,
  Sparkles,
} from "lucide-react";
import { call } from "../../lib/api";
import { t } from "../../lib/i18n";
import { askLater } from "../assistant/chat";
import type { Sample } from "../../lib/types";
import type { Workspace } from "../../hooks/useWorkspace";
import { isOnThisComputer, requireAccount } from "../../lib/account";
import type { useDelivery } from "../../hooks/useDelivery";
import { IconButton } from "../../components/ui/Primitives";
export type Delivery = ReturnType<typeof useDelivery>;
export function SoundActions({
  sample,
  workspace,
  delivery,
  onDetails,
}: {
  sample: Sample;
  workspace: Pick<Workspace, "play" | "favorite" | "fail">;
  delivery: Pick<Delivery, "prepare">;
  onDetails: (sample: Sample) => void;
}) {
  const [open, setOpen] = useState(false);
  const item = (label: string, icon: ReactNode, action: () => void) => (
    <Menu.Item className="menu-item" onSelect={action}>
      {icon}
      <span>{t(label)}</span>
    </Menu.Item>
  );
  return (
    <Menu.Root open={open} onOpenChange={setOpen}>
      <Menu.Trigger asChild>
        <IconButton
          label={`${t("Sound actions")}: ${sample.name}`}
          className="sound-actions"
        >
          <MoreHorizontal size={18} />
        </IconButton>
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Content
          className="glass-menu"
          sideOffset={6}
          collisionPadding={12}
          align="end"
        >
          <Menu.Label className="menu-label">{sample.name}</Menu.Label>
          {item(
            "Preview",
            <Play size={16} />,
            () => void workspace.play(sample),
          )}
          {item("Sound details", <Info size={16} />, () => onDetails(sample))}
          {sample.source === "cloud" &&
            item("Find sounds that fit", <Sparkles size={16} />, () =>
              askLater(`${t("Find sounds that go with")} ${sample.name}${sample.key ? ` (${sample.key}` : ""}${sample.bpm ? `${sample.key ? ", " : " ("}${sample.bpm} BPM` : ""}${sample.key || sample.bpm ? ")" : ""}`),
            )}
          {item("Ask the assistant about it", <MessageCircle size={16} />, () =>
            askLater(sample.source === "cloud" ? `${t("Tell me about the sound")} ${sample.name}` : t("Tell me about the sound I have selected")),
          )}
          {item(
            sample.favorite ? "Remove favorite" : "Favorite",
            <Heart size={16} />,
            () => void workspace.favorite(sample),
          )}
          <Menu.Separator className="menu-separator" />
          {item(
            "Prepare original",
            <Download size={16} />,
            () => void delivery.prepare(sample),
          )}
          {item(
            "Export sound…",
            <FolderOpen size={16} />,
            () => {
              const run = () => void call("export_sample", { id: sample.id }).catch(workspace.fail);
              if (isOnThisComputer(sample) || requireAccount(run)) run();
            },
          )}
          {sample.ready &&
            item(
              "Show in Finder",
              <ExternalLink size={16} />,
              () =>
                void call("reveal_sample", { id: sample.id }).catch(
                  workspace.fail,
                ),
            )}
        </Menu.Content>
      </Menu.Portal>
    </Menu.Root>
  );
}
