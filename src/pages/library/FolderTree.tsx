import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { ChevronRight, Folder, FolderOpen, Library, Search } from "lucide-react";
import type { Pack } from "../../hooks/useWorkspace";
import { folderColor } from "../../lib/folderColor";
import { t } from "../../lib/i18n";

interface Node {
  /** Unique in the tree: the pack, then the folder path inside it. */
  id: string;
  packId?: string;
  path: string;
  name: string;
  level: number;
  count?: number;
  branch: boolean;
}

const nodeId = (packId: string | undefined, path: string) => `${packId ?? ""}\n${path}`;

/** Folders by parent path. Worked out once per pack: opening one folder must not
    go through the paths of every other pack again. */
const childrenOf = new WeakMap<Pack, Map<string, string[]>>();
function folderChildren(pack: Pack): Map<string, string[]> {
  const known = childrenOf.get(pack);
  if (known) return known;
  const paths = new Set<string>();
  for (const folder of pack.folders ?? []) {
    const parts = folder.split("/").filter(Boolean);
    parts.forEach((_, i) => paths.add(parts.slice(0, i + 1).join("/")));
  }
  const children = new Map<string, string[]>();
  for (const path of paths) {
    const parent = path.slice(0, Math.max(0, path.lastIndexOf("/")));
    children.set(parent, [...(children.get(parent) ?? []), path]);
  }
  for (const paths of children.values()) paths.sort((a, b) => a.localeCompare(b));
  childrenOf.set(pack, children);
  return children;
}

/** A pack's folders as tree rows, leaving out what sits inside a closed folder. */
function folderRows(pack: Pack, open: Set<string>): Node[] {
  const children = folderChildren(pack);
  const rows: Node[] = [];
  const visit = (parent: string, level: number) => {
    if (!open.has(nodeId(pack.id, parent))) return;
    for (const path of children.get(parent) ?? []) {
      const name = path.slice(path.lastIndexOf("/") + 1);
      rows.push({ id: nodeId(pack.id, path), packId: pack.id, path, name, level, branch: children.has(path) });
      visit(path, level + 1);
    }
  };
  visit("", 2);
  return [{ id: nodeId(pack.id, ""), packId: pack.id, path: "", name: pack.name, level: 1, count: pack.count, branch: children.has("") }, ...rows];
}

/** Every folder that has to be open for this one to show, itself included. */
function trail(packId: string, path: string): string[] {
  const parts = path.split("/").filter(Boolean);
  return [nodeId(packId, ""), ...parts.map((_, i) => nodeId(packId, parts.slice(0, i + 1).join("/")))];
}

/** Packs and their folders as a browser column, like the one in a DAW. */
export function FolderTree({ packs, pack, folder, onOpen }: {
  packs: Pack[];
  pack: string | undefined;
  folder: string;
  onOpen: (packId: string | undefined, path: string) => void;
}) {
  const [open, setOpen] = useState<Set<string>>(() => new Set(pack ? trail(pack, folder) : []));
  const [find, setFind] = useState("");
  const tree = useRef<HTMLDivElement>(null);
  const current = nodeId(pack, folder);
  const [focused, setFocused] = useState(current);
  // Wherever the pack was opened from, the tree shows where the list is.
  useEffect(() => {
    setFocused(nodeId(pack, folder));
    if (pack) setOpen((now) => new Set([...now, ...trail(pack, folder)]));
  }, [pack, folder]);

  const rows = useMemo(() => {
    const word = find.trim().toLowerCase();
    const shown = word ? packs.filter((p) => p.name.toLowerCase().includes(word)) : packs;
    return shown.flatMap((p) => folderRows(p, open));
  }, [packs, open, find]);
  const all: Node = { id: nodeId(undefined, ""), path: "", name: t("All sounds"), level: 1, branch: false };
  const nodes = [all, ...rows];
  // One row takes Tab; it must be one that is on screen.
  const tabStop = nodes.some((n) => n.id === focused) ? focused : all.id;

  const toggle = (id: string, on: boolean) =>
    setOpen((now) => {
      const next = new Set(now);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });
  const focus = (index: number) => {
    const node = nodes[index];
    if (!node) return;
    setFocused(node.id);
    tree.current?.querySelectorAll<HTMLElement>('[role="treeitem"]')[index]?.focus();
  };
  const onKeyDown = (e: KeyboardEvent, node: Node, index: number) => {
    const expanded = node.branch && open.has(node.id);
    const actions: Record<string, () => void> = {
      ArrowDown: () => focus(index + 1),
      ArrowUp: () => focus(index - 1),
      Home: () => focus(0),
      End: () => focus(nodes.length - 1),
      ArrowRight: () => (node.branch && !expanded ? toggle(node.id, true) : expanded && focus(index + 1)),
      ArrowLeft: () => {
        if (expanded) return toggle(node.id, false);
        for (let i = index - 1; i >= 0; i--) if (nodes[i].level < node.level) return focus(i);
      },
      Enter: () => onOpen(node.packId, node.path),
      " ": () => onOpen(node.packId, node.path),
    };
    const action = actions[e.key];
    if (!action) return;
    e.preventDefault();
    e.stopPropagation();
    action();
  };

  return (
    <aside className="folder-browser">
      <label className="folder-find">
        <Search size={13} aria-hidden="true" />
        <input
          type="search"
          value={find}
          onChange={(e) => setFind(e.target.value)}
          placeholder={t("Find a pack")}
          aria-label={t("Find a pack")}
        />
      </label>
      <div className="folder-tree" role="tree" aria-label={t("Pack folders")} ref={tree}>
        {nodes.map((node, index) => {
          const expanded = node.branch && open.has(node.id);
          const selected = node.id === current;
          const Icon = !node.packId ? Library : expanded ? FolderOpen : Folder;
          return (
            <div
              key={node.id}
              role="treeitem"
              className="folder-node"
              aria-level={node.level}
              aria-selected={selected}
              aria-expanded={node.branch ? expanded : undefined}
              tabIndex={node.id === tabStop ? 0 : -1}
              title={node.name}
              style={{ ["--level" as string]: node.level - 1 }}
              onFocus={() => setFocused(node.id)}
              onKeyDown={(e) => onKeyDown(e, node, index)}
              onClick={() => {
                // Opening a folder shows what is in it; clicking it again folds it.
                if (node.branch) toggle(node.id, !(selected && expanded));
                onOpen(node.packId, node.path);
              }}
            >
              <span
                className="folder-caret"
                data-open={expanded}
                aria-hidden="true"
                onClick={(e) => {
                  if (!node.branch) return;
                  e.stopPropagation();
                  toggle(node.id, !expanded);
                }}
              >
                {node.branch && <ChevronRight size={13} />}
              </span>
              <Icon
                size={14}
                aria-hidden="true"
                style={node.path ? { color: folderColor(node.name) } : undefined}
              />
              <span className="folder-name">{node.name}</span>
              {node.count !== undefined && <small>{node.count.toLocaleString()}</small>}
            </div>
          );
        })}
        {find.trim() && !rows.length && <p className="folder-none">{t("No packs found")}</p>}
      </div>
    </aside>
  );
}
