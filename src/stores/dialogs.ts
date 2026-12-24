import { defineStore } from "pinia";
import { reactive } from "vue";

type Kind = "confirm" | "alert" | "prompt";

interface DialogState {
  visible: boolean;
  kind: Kind;
  title: string;
  message: string;
  input: string;
  danger: boolean;
  resolve: ((v: boolean | string | null) => void) | null;
}

interface QueuedDialog {
  kind: Kind;
  title: string;
  message: string;
  input: string;
  danger: boolean;
  resolve: (v: boolean | string | null) => void;
}

export const useDialogs = defineStore("dialogs", () => {
  const state = reactive<DialogState>({
    visible: false,
    kind: "confirm",
    title: "",
    message: "",
    input: "",
    danger: false,
    resolve: null,
  });

  // NOTE: 使用队列串行展示并发触发的弹窗，避免后者直接覆盖前者 resolve 导致悬垂 Promise
  const queue: QueuedDialog[] = [];

  function showItem(item: QueuedDialog) {
    state.kind = item.kind;
    state.message = item.message;
    state.title = item.title;
    state.danger = item.danger;
    state.input = item.input;
    state.resolve = item.resolve;
    state.visible = true;
  }

  function open(kind: Kind, message: string, opts?: { title?: string; danger?: boolean; input?: string }) {
    return new Promise<boolean | string | null>((resolve) => {
      const item: QueuedDialog = {
        kind,
        message,
        title: opts?.title ?? (kind === "confirm" ? "请确认" : kind === "prompt" ? "请输入" : "提示"),
        danger: opts?.danger ?? false,
        input: opts?.input ?? "",
        resolve,
      };
      if (state.visible) {
        queue.push(item);
      } else {
        showItem(item);
      }
    });
  }

  function done(value: boolean | string | null) {
    state.visible = false;
    const r = state.resolve;
    state.resolve = null;
    r?.(value);
    const next = queue.shift();
    if (next) {
      showItem(next);
    }
  }

  return {
    state,
    confirm: (message: string, opts?: { title?: string; danger?: boolean }) =>
      open("confirm", message, opts) as Promise<boolean>,
    alert: (message: string, title?: string) => open("alert", message, { title }).then(() => undefined),
    prompt: (message: string, input?: string, title?: string) =>
      open("prompt", message, { title, input }) as Promise<string | null>,
    accept: () => done(state.kind === "prompt" ? state.input : true),
    cancel: () => done(state.kind === "prompt" ? null : false),
  };
});