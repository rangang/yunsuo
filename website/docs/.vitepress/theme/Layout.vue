<script setup lang="ts">
import { nextTick, onMounted, provide, watch } from 'vue'
import DefaultTheme from 'vitepress/theme'
import { useData, useRoute } from 'vitepress'

const { isDark } = useData()
const route = useRoute()

/**
 * 判断浏览器是否支持 View Transitions API 且用户未开启减少动效偏好
 */
function enableTransitions() {
  return (
    typeof document !== 'undefined' &&
    'startViewTransition' in document &&
    window.matchMedia('(prefers-reduced-motion: no-preference)').matches
  )
}

// 接管 VitePress 默认主题切换，实现从点击位置扩散的商业级平滑亮/暗过渡
provide('toggle-appearance', async ({ clientX: x, clientY: y }: MouseEvent) => {
  if (!enableTransitions()) {
    isDark.value = !isDark.value
    return
  }

  const clipPath = [
    `circle(0px at ${x}px ${y}px)`,
    `circle(${Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y))}px at ${x}px ${y}px)`
  ]

  const transition = (document as Document & {
    startViewTransition: (cb: () => Promise<void>) => { ready: Promise<void> }
  }).startViewTransition(async () => {
    isDark.value = !isDark.value
    await nextTick()
  })

  await transition.ready

  document.documentElement.animate(
    { clipPath: isDark.value ? clipPath.reverse() : clipPath },
    {
      duration: 360,
      easing: 'ease-in-out',
      fill: 'forwards',
      pseudoElement: `::view-transition-${isDark.value ? 'old' : 'new'}(root)`
    }
  )
})

let zoomInstance: { detach: () => void } | null = null

/**
 * 为文档正文内的图片绑定 medium-zoom 点击放大预览
 */
async function initImageZoom() {
  if (typeof window === 'undefined') return
  await nextTick()
  if (zoomInstance) {
    zoomInstance.detach()
    zoomInstance = null
  }
  const { default: mediumZoom } = await import('medium-zoom')
  zoomInstance = mediumZoom('.vp-doc img:not(.no-zoom)', {
    background: 'var(--ys-zoom-bg)',
    margin: 24
  })
}

onMounted(() => {
  initImageZoom()
})

watch(
  () => route.path,
  () => {
    initImageZoom()
  }
)
</script>

<template>
  <DefaultTheme.Layout />
</template>
