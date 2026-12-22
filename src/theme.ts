let currentMode = "dark";
let media: MediaQueryList | null = null;
let transitionSeq = 0;

interface ViewTransitionLike {
  ready: Promise<void>;
  finished: Promise<void>;
}

type DocumentWithTransition = Document & {
  startViewTransition?: (callback: () => void | Promise<void>) => ViewTransitionLike;
};

function resolveIsDark(mode: string): boolean {
  return mode === "dark" || (mode === "system" && (media?.matches ?? true));
}

function render() {
  document.documentElement.dataset.theme = resolveIsDark(currentMode) ? "dark" : "light";
}

export function applyTheme(mode: string) {
  currentMode = mode;
  if (!media) {
    media = window.matchMedia("(prefers-color-scheme: dark)");
    media.addEventListener("change", () => {
      if (currentMode === "system") render();
    });
  }
  render();
}

/**
 * 以触发按钮为中心执行圆形展开/收起主题切换动画：
 * - 切至浅色：新主题从按钮中心向外圆形展开
 * - 切至深色：旧主题从全屏向按钮中心圆形收起
 *
 * NOTE: 动画通过 CSS 变量 + CSS @keyframes 直接绑定到 View Transition 伪元素，
 * 避免等待 transition.ready 回调的帧间隙导致浅色新视图在首帧闪白。
 *
 * @param mode 目标主题模式（dark / light / system）
 * @param event 触发点击事件，用于计算动画原点
 * @param onApplied 主题 DOM 属性更新后的同步回调
 */
export function applyThemeWithTransition(
  mode: string,
  event?: MouseEvent,
  onApplied?: () => void | Promise<void>
) {
  const prevDark = document.documentElement.dataset.theme !== "light";
  const nextDark = resolveIsDark(mode);
  const doc = document as DocumentWithTransition;
  const reduceMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  // 不支持 View Transition、系统开启减弱动态效果或实际明暗未变化时直接切换
  if (!doc.startViewTransition || reduceMotion || prevDark === nextDark) {
    applyTheme(mode);
    void onApplied?.();
    return;
  }

  let x = window.innerWidth / 2;
  let y = 0;
  if (event?.currentTarget instanceof HTMLElement) {
    const rect = event.currentTarget.getBoundingClientRect();
    x = rect.left + rect.width / 2;
    y = rect.top + rect.height / 2;
  } else if (event && (event.clientX > 0 || event.clientY > 0)) {
    x = event.clientX;
    y = event.clientY;
  }

  const endRadius = Math.hypot(
    Math.max(x, window.innerWidth - x),
    Math.max(y, window.innerHeight - y)
  );
  const root = document.documentElement;
  const isShrinking = nextDark;
  const seq = ++transitionSeq;

  root.style.setProperty("--theme-x", `${x}px`);
  root.style.setProperty("--theme-y", `${y}px`);
  root.style.setProperty("--theme-r", `${endRadius}px`);

  // NOTE: 切换期间暂时禁用子元素 CSS transition，避免 View Transition 捕获到半过渡的中间态造成闪烁
  root.classList.add("theme-transitioning");
  root.classList.toggle("theme-transition-shrink", isShrinking);
  root.classList.toggle("theme-transition-expand", !isShrinking);

  const transition = doc.startViewTransition(async () => {
    applyTheme(mode);
    await onApplied?.();
  });

  transition.finished.finally(() => {
    if (seq !== transitionSeq) return;
    root.classList.remove(
      "theme-transition-expand",
      "theme-transition-shrink",
      "theme-transitioning"
    );
  });
}