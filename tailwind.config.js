/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{vue,js,ts,jsx,tsx}"],
  theme: {
    extend: {
      fontFamily: {
        sans: ["Inter", "Segoe UI", "Microsoft YaHei", "-apple-system", "sans-serif"],
        mono: ["JetBrains Mono", "Fira Code", "Cascadia Code", "Consolas", "monospace"],
      },
      colors: {
        chrome: "var(--chrome)",
        canvas: "var(--bg)",
        panel: "var(--panel)",
        elev: "var(--elev)",
        hover: "var(--hover)",
        ink: "var(--text)",
        muted: "var(--muted)",
        faint: "var(--faint)",
        accent: "var(--cyan)",
        indigo: "var(--indigo)",
        ok: "var(--green)",
        warn: "var(--yellow)",
        danger: "var(--red)",
      },
    },
  },
  plugins: [],
};
