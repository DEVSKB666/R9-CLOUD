"use client";

import { columnSizingFeature, flexRender, rowSelectionFeature, tableFeatures, useTable, type ColumnDef, type RowData, type RowSelectionState } from "@tanstack/react-table";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useRef, useState } from "react";
import { cn } from "@/lib/utils";
import { Checkbox } from "./ui/overlay";
import { Skeleton } from "./ui/panel";

export const tableFeaturesWithSelection = tableFeatures({ rowSelectionFeature, columnSizingFeature });
export type Features = typeof tableFeaturesWithSelection;
export type Column<T extends RowData> = ColumnDef<Features, T>;

const ROW_HEIGHT = 44;

/**
 * Server-paged table. Rows beyond what fits are virtualised, so a 500-row page
 * renders ~20 rows of DOM. Selection is optional and keyed by `getRowId`.
 */
export function DataTable<T extends RowData>({
  columns,
  data,
  getRowId,
  loading,
  onRowClick,
  selectable,
  selection,
  onSelectionChange,
  empty,
  maxHeight = 640,
  label,
}: {
  columns: Column<T>[];
  data: T[];
  getRowId: (row: T) => string;
  loading?: boolean;
  onRowClick?: (row: T) => void;
  selectable?: boolean;
  selection?: RowSelectionState;
  onSelectionChange?: (next: RowSelectionState) => void;
  empty?: React.ReactNode;
  maxHeight?: number;
  label: string;
}) {
  const [internal, setInternal] = useState<RowSelectionState>({});
  const rowSelection = selection ?? internal;
  const setSelection = onSelectionChange ?? setInternal;

  const allColumns: Column<T>[] = selectable
    ? [
        {
          id: "_select",
          size: 40,
          header: ({ table }) => (
            <Checkbox
              label="เลือกทั้งหมด"
              checked={table.getIsAllRowsSelected() ? true : table.getIsSomeRowsSelected() ? "indeterminate" : false}
              onCheckedChange={(v) => table.toggleAllRowsSelected(v)}
            />
          ),
          cell: ({ row }) => (
            <span onClick={(e) => e.stopPropagation()}>
              <Checkbox label="เลือกแถว" checked={row.getIsSelected()} onCheckedChange={(v) => row.toggleSelected(v)} />
            </span>
          ),
        },
        ...columns,
      ]
    : columns;

  const table = useTable({
    features: tableFeaturesWithSelection,
    columns: allColumns,
    data,
    getRowId: (row) => getRowId(row),
    state: { rowSelection },
    onRowSelectionChange: (updater) => setSelection(typeof updater === "function" ? updater(rowSelection) : updater),
    enableRowSelection: !!selectable,
  });

  const rows = table.getRowModel().rows;
  const scrollRef = useRef<HTMLDivElement>(null);
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({ count: rows.length, getScrollElement: () => scrollRef.current, estimateSize: () => ROW_HEIGHT, overscan: 12 });
  const items = virtualizer.getVirtualItems();
  const padTop = items[0]?.start ?? 0;
  const padBottom = items.length ? virtualizer.getTotalSize() - items[items.length - 1]!.end : 0;
  const colSpan = allColumns.length;

  return (
    <div ref={scrollRef} className="overflow-auto" style={{ maxHeight }}>
      <table className="w-full border-separate border-spacing-0 text-sm" aria-label={label} aria-rowcount={rows.length}>
        <thead className="sticky top-0 z-10 bg-surface">
          {table.getHeaderGroups().map((group) => (
            <tr key={group.id}>
              {group.headers.map((header) => (
                <th
                  key={header.id}
                  scope="col"
                  style={{ width: header.column.columnDef.size }}
                  className="h-10 border-b border-border px-3 text-left text-[12px] font-medium whitespace-nowrap text-muted first:pl-4 last:pr-4"
                >
                  {header.isPlaceholder ? null : flexRender(header.column.columnDef.header, header.getContext())}
                </th>
              ))}
            </tr>
          ))}
        </thead>
        <tbody>
          {loading && rows.length === 0
            ? Array.from({ length: 6 }, (_, i) => (
                <tr key={i}>
                  <td colSpan={colSpan} className="border-b border-border px-4 py-3">
                    <Skeleton className="h-4 w-full max-w-md" />
                  </td>
                </tr>
              ))
            : null}
          {!loading && rows.length === 0 ? (
            <tr>
              <td colSpan={colSpan}>{empty ?? <p className="px-4 py-10 text-center text-[13px] text-muted">ไม่มีรายการ</p>}</td>
            </tr>
          ) : null}
          {padTop > 0 ? (
            <tr aria-hidden>
              <td colSpan={colSpan} style={{ height: padTop }} />
            </tr>
          ) : null}
          {items.map((item) => {
            const row = rows[item.index]!;
            return (
              <tr
                key={row.id}
                data-selected={row.getIsSelected() || undefined}
                onClick={onRowClick ? () => onRowClick(row.original) : undefined}
                onKeyDown={onRowClick ? (e) => (e.key === "Enter" ? onRowClick(row.original) : undefined) : undefined}
                tabIndex={onRowClick ? 0 : undefined}
                className={cn("group h-11 data-[selected]:bg-primary-soft", onRowClick && "cursor-pointer hover:bg-surface-2 focus-visible:bg-surface-2 focus-visible:outline-none")}
              >
                {row.getAllCells().map((cell) => (
                  <td key={cell.id} className="max-w-0 truncate border-b border-border px-3 align-middle first:pl-4 last:pr-4">
                    {flexRender(cell.column.columnDef.cell, cell.getContext())}
                  </td>
                ))}
              </tr>
            );
          })}
          {padBottom > 0 ? (
            <tr aria-hidden>
              <td colSpan={colSpan} style={{ height: padBottom }} />
            </tr>
          ) : null}
        </tbody>
      </table>
    </div>
  );
}
