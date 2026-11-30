export interface ConfirmDialogOptions {
  title?: string;
  message: string;
  confirmLabel?: string;
  cancelLabel?: string;
  tone?: "default" | "danger";
}

type ConfirmHandler = (options: ConfirmDialogOptions) => Promise<boolean>;

let activeHandler: ConfirmHandler | null = null;

export function registerConfirmDialogHandler(handler: ConfirmHandler): () => void {
  activeHandler = handler;
  return () => {
    if (activeHandler === handler) {
      activeHandler = null;
    }
  };
}

/**
 * Prompts the user for an explicit confirmation using the mounted desktop themed
 * dialog host (`GlobalConfirmHost`), falling back synchronously to `window.confirm`
 * only when no host is mounted (e.g. isolated component unit tests).
 */
export function confirmAction(input: string | ConfirmDialogOptions): boolean | Promise<boolean> {
  const options: ConfirmDialogOptions = typeof input === "string" ? { message: input } : input;
  if (activeHandler) {
    return activeHandler(options);
  }
  if (typeof window !== "undefined" && typeof window.confirm === "function") {
    return window.confirm(options.message);
  }
  return false;
}

export function requestConfirm(input: string | ConfirmDialogOptions): Promise<boolean> {
  return Promise.resolve(confirmAction(input));
}

export function withConfirm(
  input: string | ConfirmDialogOptions,
  onConfirmed: () => void,
): void {
  const decision = confirmAction(input);
  if (decision instanceof Promise) {
    void decision.then((ok) => {
      if (ok) onConfirmed();
    });
  } else if (decision) {
    onConfirmed();
  }
}
