import { createApp } from "vue";
import { createPinia } from "pinia";
import App from "./App.vue";
import "./styles/base.css";
import { api } from "./ipc";
import { applyTheme } from "./theme";

createApp(App).use(createPinia()).mount("#app");

// 禁用 WebView 默认浏览器右键菜单，保持桌面应用体验（不影响 Ctrl+C / Ctrl+V 快捷键）
document.addEventListener("contextmenu", (e) => {
  e.preventDefault();
});

api.getSetting("theme", "dark").then(applyTheme).catch(() => applyTheme("dark"));