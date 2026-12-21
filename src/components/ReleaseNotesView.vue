<script setup lang="ts">
import { computed } from "vue";
import { parseReleaseNotes, type InlineToken } from "@/utils/releaseNotes";

const props = withDefaults(
  defineProps<{
    content?: string;
    fallback?: string;
  }>(),
  {
    content: "",
    fallback: "包含功能优化与问题修复，建议升级到最新版本。",
  }
);

const blocks = computed(() => parseReleaseNotes(props.content));

/**
 * 判断列表项是否以加粗标题开头且包含子列表，便于采用分组卡片式层级排版
 */
function hasLeadingStrongTitle(tokens: InlineToken[]): boolean {
  return tokens.length > 0 && tokens[0].type === "strong";
}
</script>

<template>
  <div class="rn-root">
    <p v-if="blocks.length === 0" class="rn-fallback">{{ fallback }}</p>

    <template v-else>
      <template v-for="(block, idx) in blocks" :key="idx">
        <!-- 分组标题：识别常见变更分类（新增/优化/修复等）时渲染语义徽章 -->
        <div
          v-if="block.type === 'heading'"
          class="rn-heading"
          :class="[`rn-h${Math.min(block.level, 4)}`, { 'has-tone': Boolean(block.tone) }]"
        >
          <span v-if="block.tone" class="rn-badge" :class="`tone-${block.tone}`">
            <span class="rn-badge-dot" />
            <span>{{ block.text }}</span>
          </span>
          <span v-else class="rn-heading-text">{{ block.text }}</span>
          <span class="rn-heading-line" />
        </div>

        <!-- 列表块（支持主条目 + 缩进子条目两级及更深嵌套） -->
        <component
          :is="block.ordered ? 'ol' : 'ul'"
          v-else-if="block.type === 'list'"
          class="rn-list"
          :class="{ 'is-ordered': block.ordered }"
        >
          <li
            v-for="(item, itemIdx) in block.items"
            :key="itemIdx"
            class="rn-item"
            :class="{
              'has-children': item.children.length > 0,
              'is-group-item': item.children.length > 0 && hasLeadingStrongTitle(item.tokens),
            }"
          >
            <div class="rn-item-line">
              <span v-if="!block.ordered" class="rn-bullet" :class="{ 'is-group': item.children.length > 0 }" />
              <span v-else class="rn-order-num mono">{{ itemIdx + 1 }}.</span>
              <span class="rn-inline">
                <template v-for="(tok, tIdx) in item.tokens" :key="tIdx">
                  <strong v-if="tok.type === 'strong'" class="rn-strong">{{ tok.text }}</strong>
                  <em v-else-if="tok.type === 'em'" class="rn-em">{{ tok.text }}</em>
                  <code v-else-if="tok.type === 'code'" class="rn-code mono">{{ tok.text }}</code>
                  <a
                    v-else-if="tok.type === 'link'"
                    class="rn-link"
                    :href="tok.href"
                    target="_blank"
                    rel="noopener noreferrer"
                  >
                    {{ tok.text }}
                  </a>
                  <template v-else>{{ tok.text }}</template>
                </template>
              </span>
            </div>

            <!-- 子列表 -->
            <ul v-if="item.children.length > 0" class="rn-sublist">
              <li v-for="(sub, subIdx) in item.children" :key="subIdx" class="rn-subitem">
                <span class="rn-sub-bullet" />
                <div class="rn-sub-body">
                  <span class="rn-inline">
                    <template v-for="(tok, tIdx) in sub.tokens" :key="tIdx">
                      <strong v-if="tok.type === 'strong'" class="rn-strong">{{ tok.text }}</strong>
                      <em v-else-if="tok.type === 'em'" class="rn-em">{{ tok.text }}</em>
                      <code v-else-if="tok.type === 'code'" class="rn-code mono">{{ tok.text }}</code>
                      <a
                        v-else-if="tok.type === 'link'"
                        class="rn-link"
                        :href="tok.href"
                        target="_blank"
                        rel="noopener noreferrer"
                      >
                        {{ tok.text }}
                      </a>
                      <template v-else>{{ tok.text }}</template>
                    </template>
                  </span>

                  <!-- 三级嵌套兜底 -->
                  <ul v-if="sub.children.length > 0" class="rn-sublist rn-sublist-deep">
                    <li v-for="(deep, deepIdx) in sub.children" :key="deepIdx" class="rn-subitem">
                      <span class="rn-sub-bullet" />
                      <span class="rn-inline">
                        <template v-for="(tok, tIdx) in deep.tokens" :key="tIdx">
                          <strong v-if="tok.type === 'strong'" class="rn-strong">{{ tok.text }}</strong>
                          <em v-else-if="tok.type === 'em'" class="rn-em">{{ tok.text }}</em>
                          <code v-else-if="tok.type === 'code'" class="rn-code mono">{{ tok.text }}</code>
                          <a
                            v-else-if="tok.type === 'link'"
                            class="rn-link"
                            :href="tok.href"
                            target="_blank"
                            rel="noopener noreferrer"
                          >
                            {{ tok.text }}
                          </a>
                          <template v-else>{{ tok.text }}</template>
                        </template>
                      </span>
                    </li>
                  </ul>
                </div>
              </li>
            </ul>
          </li>
        </component>

        <!-- 引用块 -->
        <blockquote v-else-if="block.type === 'quote'" class="rn-quote">
          <template v-for="(tok, tIdx) in block.tokens" :key="tIdx">
            <strong v-if="tok.type === 'strong'" class="rn-strong">{{ tok.text }}</strong>
            <em v-else-if="tok.type === 'em'" class="rn-em">{{ tok.text }}</em>
            <code v-else-if="tok.type === 'code'" class="rn-code mono">{{ tok.text }}</code>
            <a
              v-else-if="tok.type === 'link'"
              class="rn-link"
              :href="tok.href"
              target="_blank"
              rel="noopener noreferrer"
            >
              {{ tok.text }}
            </a>
            <template v-else>{{ tok.text }}</template>
          </template>
        </blockquote>

        <!-- 分割线 -->
        <hr v-else-if="block.type === 'hr'" class="rn-hr" />

        <!-- 普通段落 -->
        <p v-else class="rn-paragraph">
          <template v-for="(tok, tIdx) in block.tokens" :key="tIdx">
            <strong v-if="tok.type === 'strong'" class="rn-strong">{{ tok.text }}</strong>
            <em v-else-if="tok.type === 'em'" class="rn-em">{{ tok.text }}</em>
            <code v-else-if="tok.type === 'code'" class="rn-code mono">{{ tok.text }}</code>
            <a
              v-else-if="tok.type === 'link'"
              class="rn-link"
              :href="tok.href"
              target="_blank"
              rel="noopener noreferrer"
            >
              {{ tok.text }}
            </a>
            <template v-else>{{ tok.text }}</template>
          </template>
        </p>
      </template>
    </template>
  </div>
</template>

<style scoped>
.rn-root {
  display: flex;
  flex-direction: column;
  gap: 10px;
  font-size: 12.5px;
  line-height: 1.65;
  color: var(--text);
  word-break: break-word;
  user-select: text;
}

.rn-fallback {
  color: var(--muted);
  margin: 0;
}

/* ===== 分类标题 ===== */
.rn-heading {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 4px;
}

.rn-heading:first-child {
  margin-top: 0;
}

.rn-heading-text {
  font-size: 13px;
  font-weight: 700;
  color: var(--text);
  letter-spacing: 0.01em;
  flex: none;
}

.rn-h3 .rn-heading-text,
.rn-h4 .rn-heading-text {
  font-size: 12.5px;
}

.rn-heading-line {
  flex: 1;
  height: 1px;
  background: var(--border);
}

.rn-badge {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 2px 8px;
  border-radius: 999px;
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1.4;
  flex: none;
  border: 1px solid transparent;
}

.rn-badge-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: currentColor;
  flex: none;
}

.rn-badge.tone-green {
  color: var(--green);
  background: var(--green-dim);
  border-color: rgba(16, 185, 129, 0.22);
}

.rn-badge.tone-cyan {
  color: var(--cyan);
  background: var(--cyan-dim);
  border-color: var(--border-accent);
}

.rn-badge.tone-yellow {
  color: var(--yellow);
  background: var(--yellow-dim);
  border-color: rgba(245, 158, 11, 0.24);
}

.rn-badge.tone-red {
  color: var(--red);
  background: var(--red-dim);
  border-color: rgba(244, 63, 94, 0.24);
}

.rn-badge.tone-indigo {
  color: var(--indigo);
  background: var(--indigo-dim);
  border-color: rgba(129, 140, 248, 0.24);
}

.rn-badge.tone-neutral {
  color: var(--muted);
  background: var(--hover);
  border-color: var(--border);
}

/* ===== 列表 ===== */
.rn-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.rn-item {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.rn-item-line {
  display: flex;
  align-items: flex-start;
  gap: 8px;
}

.rn-bullet {
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: var(--cyan);
  margin-top: 8px;
  flex: none;
  opacity: 0.85;
}

.rn-bullet.is-group {
  width: 6px;
  height: 6px;
  margin-top: 7.5px;
  opacity: 1;
}

.rn-order-num {
  font-size: 11.5px;
  font-weight: 600;
  color: var(--cyan);
  margin-top: 1px;
  min-width: 16px;
  flex: none;
}

.rn-sublist {
  list-style: none;
  margin: 0 0 2px 2px;
  padding: 2px 0 2px 13px;
  border-left: 1.5px solid var(--border-light);
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.rn-sublist-deep {
  margin-top: 4px;
}

.rn-subitem {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  color: var(--muted);
  font-size: 12px;
  line-height: 1.62;
}

.rn-sub-bullet {
  width: 4px;
  height: 4px;
  border-radius: 50%;
  background: var(--faint);
  margin-top: 8px;
  flex: none;
}

.rn-sub-body {
  flex: 1;
  min-width: 0;
}

/* ===== 行内元素 ===== */
.rn-inline {
  flex: 1;
  min-width: 0;
}

.rn-strong {
  font-weight: 600;
  color: var(--text);
}

.rn-em {
  font-style: italic;
}

.rn-code {
  display: inline;
  padding: 1px 5px;
  margin: 0 1px;
  border-radius: 4px;
  font-size: 11.5px;
  color: var(--cyan);
  background: var(--panel);
  border: 1px solid var(--border);
  vertical-align: baseline;
}

.rn-link {
  color: var(--cyan);
  text-decoration: none;
  border-bottom: 1px dashed var(--border-accent);
  transition: opacity 0.14s ease, border-color 0.14s ease;
}

.rn-link:hover {
  opacity: 0.85;
  border-bottom-style: solid;
}

/* ===== 引用、段落、分割线 ===== */
.rn-quote {
  margin: 0;
  padding: 6px 10px;
  border-left: 2.5px solid var(--cyan);
  border-radius: 0 6px 6px 0;
  background: var(--panel);
  color: var(--muted);
  font-size: 12px;
}

.rn-hr {
  border: none;
  border-top: 1px solid var(--border);
  margin: 2px 0;
}

.rn-paragraph {
  margin: 0;
  color: var(--muted);
  font-size: 12px;
  line-height: 1.65;
}
</style>
