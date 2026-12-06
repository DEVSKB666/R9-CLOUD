"use client";

import { useState } from "react";
import { Button } from "./ui/button";
import { Field, Input, Textarea } from "./ui/field";
import { Dialog, DialogContent } from "./ui/overlay";

export interface ConfirmOptions {
  title: string;
  description: string;
  confirmLabel: string;
  destructive?: boolean;
  /** Audited actions need a reason (the Core requires 8+ characters). */
  reason?: boolean;
  /** For irreversible actions: the user types this word to enable the button. */
  typeToConfirm?: string;
}

/**
 * Confirmation with an optional reason and typed confirmation.
 * `onConfirm` receives the reason; throwing keeps the dialog open.
 */
export function ConfirmDialog({ open, onOpenChange, options, onConfirm }: { open: boolean; onOpenChange: (open: boolean) => void; options: ConfirmOptions; onConfirm: (reason: string) => Promise<void> }) {
  const [reason, setReason] = useState("");
  const [typed, setTyped] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const reasonOk = !options.reason || reason.trim().length >= 8;
  const typedOk = !options.typeToConfirm || typed.trim() === options.typeToConfirm;

  const close = (value: boolean) => {
    if (busy) return;
    if (!value) {
      setReason("");
      setTyped("");
      setError(null);
    }
    onOpenChange(value);
  };

  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent title={options.title} description={options.description}>
        <form
          className="grid gap-4"
          onSubmit={async (e) => {
            e.preventDefault();
            if (!reasonOk || !typedOk) return;
            setBusy(true);
            setError(null);
            try {
              await onConfirm(reason.trim());
              setBusy(false);
              close(false);
            } catch (err) {
              setBusy(false);
              setError(err instanceof Error ? err.message : "ทำรายการไม่สำเร็จ");
            }
          }}
        >
          {options.reason ? (
            <Field label="เหตุผล" htmlFor="confirm-reason" hint="บันทึกลง Audit log อย่างน้อย 8 ตัวอักษร">
              <Textarea id="confirm-reason" value={reason} onChange={(e) => setReason(e.target.value)} maxLength={500} autoFocus />
            </Field>
          ) : null}
          {options.typeToConfirm ? (
            <Field label={`พิมพ์ ${options.typeToConfirm} เพื่อยืนยัน`} htmlFor="confirm-typed">
              <Input id="confirm-typed" value={typed} onChange={(e) => setTyped(e.target.value)} autoComplete="off" />
            </Field>
          ) : null}
          {error ? (
            <p className="text-[13px] text-destructive" role="alert">
              {error}
            </p>
          ) : null}
          <div className="flex justify-end gap-2">
            <Button onClick={() => close(false)} disabled={busy}>
              ยกเลิก
            </Button>
            <Button type="submit" variant={options.destructive ? "destructive" : "primary"} disabled={!reasonOk || !typedOk} loading={busy}>
              {options.confirmLabel}
            </Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}

/** Convenience hook: `const c = useConfirm(); c.ask({...}, fn)` then render `c.dialog`. */
export function useConfirm() {
  const [state, setState] = useState<{ options: ConfirmOptions; run: (reason: string) => Promise<void> } | null>(null);
  const [open, setOpen] = useState(false);
  return {
    ask(options: ConfirmOptions, run: (reason: string) => Promise<void>) {
      setState({ options, run });
      setOpen(true);
    },
    dialog: state ? <ConfirmDialog open={open} onOpenChange={setOpen} options={state.options} onConfirm={state.run} /> : null,
  };
}
