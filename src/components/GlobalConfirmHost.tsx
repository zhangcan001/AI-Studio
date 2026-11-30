import { useCallback, useEffect, useRef, useState } from "react";
import {
  registerConfirmDialogHandler,
  type ConfirmDialogOptions,
} from "../services/confirmDialog";

interface PendingConfirm {
  options: ConfirmDialogOptions;
  resolve: (accepted: boolean) => void;
}

/**
 * Mounted once in App shell to render all action confirmations in a themed
 * `<dialog>` instead of native browser/WebView `window.confirm()` popups.
 */
export function GlobalConfirmHost() {
  const [current, setCurrent] = useState<PendingConfirm | null>(null);
  const queueRef = useRef<PendingConfirm[]>([]);
  const activeRef = useRef<PendingConfirm | null>(null);
  const dialogRef = useRef<HTMLDialogElement>(null);

  const openNext = useCallback(() => {
    if (activeRef.current) return;
    const next = queueRef.current.shift() ?? null;
    activeRef.current = next;
    setCurrent(next);
  }, []);

  const finish = useCallback(
    (accepted: boolean) => {
      const done = activeRef.current;
      activeRef.current = null;
      if (dialogRef.current?.open) {
        dialogRef.current.close();
      }
      setCurrent(null);
      done?.resolve(accepted);
      openNext();
    },
    [openNext],
  );

  useEffect(() => {
    const unregister = registerConfirmDialogHandler(
      (options) =>
        new Promise<boolean>((resolve) => {
          queueRef.current.push({ options, resolve });
          openNext();
        }),
    );
    return () => {
      unregister();
      activeRef.current?.resolve(false);
      activeRef.current = null;
      for (const pending of queueRef.current.splice(0)) {
        pending.resolve(false);
      }
    };
  }, [openNext]);

  useEffect(() => {
    const el = dialogRef.current;
    if (current && el && !el.open) {
      if (typeof el.showModal === "function") {
        el.showModal();
      } else {
        el.setAttribute("open", "");
      }
    }
  }, [current]);

  if (!current) return null;

  const {
    title = "确认操作",
    message,
    confirmLabel = "确定",
    cancelLabel = "取消",
    tone = "default",
  } = current.options;

  return (
    <dialog
      ref={dialogRef}
      className={`route-draft-confirmation${tone === "danger" ? " is-danger" : ""}`}
      aria-labelledby="global-confirm-title"
      onCancel={(event) => {
        event.preventDefault();
        finish(false);
      }}
    >
      <h2 id="global-confirm-title">{title}</h2>
      <p>{message}</p>
      <div>
        <button type="button" autoFocus onClick={() => finish(false)}>
          {cancelLabel}
        </button>
        <button
          type="button"
          className={tone === "danger" ? "library-danger" : "primary"}
          onClick={() => finish(true)}
        >
          {confirmLabel}
        </button>
      </div>
    </dialog>
  );
}
