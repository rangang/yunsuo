import { createApp } from "vue";
import { createPinia } from "pinia";
import App from "./App.vue";
import "./styles/base.css";
import { api } from "./ipc";
import { applyTheme } from "./theme";

createApp(App).use(createPinia()).mount("#app");

// 禁用非编辑区 WebView 默认右键菜单；保留输入框与可编辑区域右键，避免 macOS 等平台无法右键复制粘贴
document.addEventListener("contextmenu", (e) => {
  const target = e.target as HTMLElement | null;
  if (
    target &&
    (target.tagName === "INPUT" ||
      target.tagName === "TEXTAREA" ||
      target.isContentEditable)
  ) {
    return;
  }
  e.preventDefault();
});

api.getSetting("theme", "dark").then(applyTheme).catch(() => applyTheme("dark"));