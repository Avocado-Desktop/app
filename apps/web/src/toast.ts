export const toasts = new EventTarget();
export const toast = (message: string) => void toasts.dispatchEvent(new CustomEvent('toast', { detail: message }));
