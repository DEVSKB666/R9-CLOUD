import {
  forwardRef,
  useRef,
  useId,
  type ButtonHTMLAttributes,
  type ReactNode,
} from "react";
import * as Dialog from "@radix-ui/react-dialog";
import * as Popover from "@radix-ui/react-popover";
import { X } from "lucide-react";
import { t } from "../../lib/i18n";
export const IconButton = forwardRef<
  HTMLButtonElement,
  ButtonHTMLAttributes<HTMLButtonElement> & { label: string }
>(function IconButton({ label, className = "", children, ...props }, ref) {
  return (
    <button
      ref={ref}
      type="button"
      className={`icon-button ${className}`}
      aria-label={t(label)}
      title={t(label)}
      {...props}
    >
      {children}
    </button>
  );
});
export function Sheet({
  open,
  onOpenChange,
  title,
  description,
  children,
  side = "right",
  className = "",
  returnFocusFallback,
}: {
  open: boolean;
  onOpenChange: (value: boolean) => void;
  title: string;
  description?: string;
  children: ReactNode;
  side?: "left" | "right" | "bottom" | "center";
  className?: string;
  returnFocusFallback?: () => HTMLElement | null;
}) {
  const returnFocus = useRef<HTMLElement | null>(null);
  const descriptionId = useId();
  if (open && !returnFocus.current)
    returnFocus.current =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="sheet-overlay" />
        <Dialog.Content
          className={`sheet sheet-${side} ${className}`}
          onCloseAutoFocus={(e) => {
            e.preventDefault();
            const target = returnFocus.current;
            returnFocus.current = null;
            if (target?.isConnected) target.focus();
            else returnFocusFallback?.()?.focus();
          }}
          aria-describedby={description ? descriptionId : undefined}
        >
          <div className="sheet-heading">
            <div>
              <Dialog.Title>{t(title)}</Dialog.Title>
              {description && (
                <Dialog.Description id={descriptionId}>
                  {t(description)}
                </Dialog.Description>
              )}
            </div>
            <Dialog.Close asChild>
              <IconButton label="Close">
                <X size={18} />
              </IconButton>
            </Dialog.Close>
          </div>
          <div className="sheet-body">{children}</div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
export function GlassPopover({
  trigger,
  children,
  label,
  open,
  onOpenChange,
  className = "",
  align = "end",
}: {
  trigger: ReactNode;
  children: ReactNode;
  label: string;
  align?: "start" | "end";
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  className?: string;
}) {
  return (
    <Popover.Root open={open} onOpenChange={onOpenChange}>
      <Popover.Trigger asChild>{trigger}</Popover.Trigger>
      <Popover.Portal>
        <Popover.Content
          className={`glass-popover ${className}`}
          aria-label={t(label)}
          sideOffset={10}
          collisionPadding={12}
          align={align}
          // Closed because another menu was opened: leave the focus there.
          // Taking it back would close the new menu at once.
          onCloseAutoFocus={(event) => {
            if (document.activeElement?.closest('[role="dialog"], [role="menu"]')) event.preventDefault();
          }}
        >
          <div className="popover-heading">
            <h2>{t(label)}</h2>
            <Popover.Close asChild>
              <IconButton label="Close">
                <X size={15} />
              </IconButton>
            </Popover.Close>
          </div>
          {children}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
