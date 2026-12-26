<script setup lang="ts">
import { computed, reactive, ref } from "vue";
import { Search, X } from "lucide-vue-next";
import { api, pickDirectory } from "@/ipc";
import type { LocalServiceInput, ScannedMavenModule } from "@/ipc/types";
import { useLocalRunStore } from "@/stores/localRun";
import UiDialog from "@/components/ui/UiDialog.vue";
import UiCheckbox from "@/components/ui/UiCheckbox.vue";

const emit = defineEmits<{ (e: "close"): void; (e: "imported"): void }>();
const localRun = useLocalRunStore();

interface ModuleRow extends ScannedMavenModule {
  selected: boolean;
  alreadyImported: boolean;
  sortOrder: number;
  portText: string;
}

function normPath(p: string): string {
  return p.trim().replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();
}

const rootDir = ref("");
const rows = ref<ModuleRow[]>([]);
const scanning = ref(false);
const importing = ref(false);
const error = ref("");
const keyword = ref("");
const filterMode = ref<"all" | "bootable" | "unimported">("all");

const batch = reactive({
  groupName: "",
  springProfile: "dev",
  jvmArgs: "-Xms64m -Xmx384m",
  autoBuildCmd: true,
});

const JVM_PRESETS = [
  { label: "极致 192M", value: "-Xms32m -Xmx192m -Dspring.main.lazy-initialization=true" },
  { label: "极省 256M", value: "-Xms64m -Xmx256m" },
  { label: "推荐 384M", value: "-Xms64m -Xmx384m" },
  { label: "充裕 512M", value: "-Xms128m -Xmx512m" },
];

const selectedRows = computed(() => rows.value.filter((r) => r.selected));
const bootableCount = computed(() => rows.value.filter((r) => r.is_bootable).length);
const unimportedBootableCount = computed(
  () => rows.value.filter((r) => r.is_bootable && !r.alreadyImported).length,
);

const filteredRows = computed(() => {
  const kw = keyword.value.trim().toLowerCase();
  return rows.value.filter((r) => {
    if (filterMode.value === "bootable" && !r.is_bootable) return false;
    if (filterMode.value === "unimported" && (!r.is_bootable || r.alreadyImported)) return false;
    if (!kw) return true;
    return (
      r.name.toLowerCase().includes(kw) ||
      r.module_path.toLowerCase().includes(kw) ||
      r.reason.toLowerCase().includes(kw) ||
      r.portText.includes(kw)
    );
  });
});

const isAllVisibleSelected = computed(
  () => filteredRows.value.length > 0 && filteredRows.value.every((r) => r.selected),
);

function toggleSelectAllVisible(checked: boolean) {
  for (const r of filteredRows.value) {
    r.selected = checked;
  }
}

async function browseAndScan() {
  const dir = await pickDirectory();
  if (!dir) return;
  rootDir.value = dir;
  const folder = dir.split(/[\\/]/).filter(Boolean).pop() ?? "";
  if (!batch.groupName && folder) batch.groupName = folder;
  await scan();
}

async function scan() {
  error.value = "";
  if (!rootDir.value.trim()) {
    error.value = "请先选择包含父 pom.xml 的项目根目录";
    return;
  }
  scanning.value = true;
  try {
    const mods = await api.scanMavenModules(rootDir.value.trim());
    const rootNorm = normPath(rootDir.value);
    const existingKeys = new Set(
      localRun.services
        .filter((s) => normPath(s.work_dir) === rootNorm)
        .map((s) => normPath(s.module_path)),
    );
    let order = 1;
    rows.value = mods.map((m) => {
      const imported = existingKeys.has(normPath(m.module_path));
      return {
        ...m,
        alreadyImported: imported,
        selected: m.is_bootable && !imported,
        sortOrder: m.is_bootable ? order++ : 0,
        portText: m.detected_port > 0 ? String(m.detected_port) : "",
      };
    });
    if (!batch.groupName) {
      batch.groupName = rootDir.value.split(/[\\/]/).filter(Boolean).pop() ?? "";
    }
  } catch (e) {
    error.value = String(e);
    rows.value = [];
  } finally {
    scanning.value = false;
  }
}

async function importSelected() {
  if (selectedRows.value.length === 0) return;
  error.value = "";
  importing.value = true;
  try {
    const inputs: LocalServiceInput[] = selectedRows.value.map((r) => {
      const mod = r.module_path.trim();
      const buildCmd = batch.autoBuildCmd
        ? mod
          ? `mvn install -pl ${mod} -am -DskipTests`
          : "mvn compile -DskipTests"
        : "";
      return {
        name: r.name,
        group_name: batch.groupName.trim(),
        work_dir: rootDir.value.trim(),
        module_path: mod,
        run_mode: "maven",
        build_command: buildCmd,
        run_command: "",
        spring_profile: batch.springProfile.trim(),
        jvm_args: batch.jvmArgs.trim(),
        env_vars: "",
        port: parseInt(r.portText, 10) || 0,
        jdwp_port: 0,
        sort_order: r.sortOrder || 0,
      };
    });
    await api.batchSaveLocalServices(inputs);
    emit("imported");
    emit("close");
  } catch (e) {
    error.value = String(e);
  } finally {
    importing.value = false;
  }
}
</script>

<template>
  <UiDialog width="860px" @close="emit('close')">
    <template #header>
      <div style="display: flex; align-items: center; gap: 10px">
        <span class="ui-dialog-title">扫描 Maven 多模块项目</span>
        <span class="tag blue">批量导入微服务</span>
      </div>
    </template>
    <div class="m-desc">选择包含父 pom.xml 的根目录，自动识别所有可启动的 Spring Boot 子模块并推测端口</div>

      <div class="scan-path-row">
        <input v-model="rootDir" class="input mono" placeholder="D:\projects\my-cloud" @keyup.enter="scan" />
        <button type="button" class="btn ghost sm" @click="browseAndScan">浏览目录</button>
        <button type="button" class="btn ghost sm" :disabled="scanning" @click="scan">
          {{ scanning ? "扫描中…" : "重新扫描" }}
        </button>
      </div>

      <template v-if="rows.length > 0">
        <!-- 模块筛选工具栏 -->
        <div class="mod-toolbar">
          <div class="mod-search-wrap">
            <Search :size="14" :stroke-width="2" class="mod-search-icon" />
            <input
              v-model="keyword"
              class="mod-search-input"
              placeholder="筛选模块名、路径或端口..."
            />
            <button
              v-if="keyword"
              type="button"
              class="mod-search-clear"
              aria-label="清空筛选"
              @click="keyword = ''"
            >
              <X :size="13" :stroke-width="2" />
            </button>
          </div>
          <div class="mod-filter-tabs">
            <button
              type="button"
              class="filter-tab"
              :class="{ active: filterMode === 'all' }"
              @click="filterMode = 'all'"
            >
              全部 <span>{{ rows.length }}</span>
            </button>
            <button
              type="button"
              class="filter-tab"
              :class="{ active: filterMode === 'bootable' }"
              @click="filterMode = 'bootable'"
            >
              可启动 <span>{{ bootableCount }}</span>
            </button>
            <button
              type="button"
              class="filter-tab"
              :class="{ active: filterMode === 'unimported' }"
              @click="filterMode = 'unimported'"
            >
              待导入 <span>{{ unimportedBootableCount }}</span>
            </button>
          </div>
        </div>

        <div class="mod-table-wrap">
          <table class="mod-table">
            <thead>
              <tr>
                <th class="col-check">
                  <UiCheckbox
                    :model-value="isAllVisibleSelected"
                    :disabled="filteredRows.length === 0"
                    @update:model-value="toggleSelectAllVisible"
                  />
                </th>
                <th>子模块名称</th>
                <th class="col-type">类型识别</th>
                <th class="col-port">端口</th>
                <th class="col-order">启动顺序</th>
              </tr>
            </thead>
            <tbody>
              <tr
                v-for="r in filteredRows"
                :key="r.module_path || r.name"
                :class="{ dim: !r.selected && !r.is_bootable, selected: r.selected }"
                @click="r.selected = !r.selected"
              >
                <td class="col-check" @click.stop>
                  <UiCheckbox v-model="r.selected" />
                </td>
                <td class="col-name">
                  <div class="mod-name">{{ r.name }}</div>
                  <div class="mod-sub mono">{{ r.module_path ? `${r.module_path}/pom.xml` : "pom.xml" }}</div>
                </td>
                <td class="col-type">
                  <div class="type-tags">
                    <span class="tag" :class="r.is_bootable ? 'green' : 'gray'">{{ r.reason }}</span>
                    <span v-if="r.alreadyImported" class="tag yellow">已导入</span>
                  </div>
                </td>
                <td class="col-port" @click.stop>
                  <input v-model="r.portText" class="mini-input mono" placeholder="自动" />
                </td>
                <td class="col-order" @click.stop>
                  <input v-model.number="r.sortOrder" type="number" min="0" class="mini-input mono order-input" />
                </td>
              </tr>
              <tr v-if="filteredRows.length === 0">
                <td colspan="5" class="mod-empty-row">当前筛选条件下无匹配模块</td>
              </tr>
            </tbody>
          </table>
        </div>
      </template>
      <div v-else class="scan-empty">
        点击上方「浏览目录」选择 Maven 父项目根目录，自动解析 <code>&lt;modules&gt;</code> 并识别可启动微服务
      </div>

      <div class="batch-box">
        <div class="batch-title">批量默认运行配置（导入后每个服务仍可单独微调）</div>
        <div class="batch-grid">
          <div class="field">
            <label>服务分组名</label>
            <input v-model="batch.groupName" class="input" placeholder="如：my-cloud" />
          </div>
          <div class="field">
            <label>Spring Profile</label>
            <input v-model="batch.springProfile" class="input mono" placeholder="dev" />
          </div>
          <div class="field">
            <label>JVM 内存参数</label>
            <input v-model="batch.jvmArgs" class="input mono" placeholder="-Xms64m -Xmx384m" />
            <div class="preset-row">
              <button
                v-for="p in JVM_PRESETS"
                :key="p.value"
                type="button"
                class="preset-chip"
                :class="{ active: batch.jvmArgs.trim() === p.value }"
                @click="batch.jvmArgs = p.value"
              >
                {{ p.label }}
              </button>
            </div>
          </div>
        </div>
        <div style="margin-top: 10px">
          <UiCheckbox v-model="batch.autoBuildCmd">
            <span>「编译并重启」自动生成前置命令：<code class="mono" style="color: var(--cyan)">mvn install -pl &lt;模块&gt; -am -DskipTests</code></span>
          </UiCheckbox>
        </div>
      </div>

      <div v-if="error" style="margin-top: 10px; padding: 8px 12px; border-radius: 7px; font-size: 12px; background: var(--red-dim); color: var(--red)">{{ error }}</div>

    <template #footer>
      <span style="margin-right: auto; font-size: 12px; color: var(--muted)">
        已选中 <b style="color: var(--text)">{{ selectedRows.length }}</b> 个微服务（共 {{ rows.length }} 个模块）
      </span>
      <button type="button" class="btn ghost sm" @click="emit('close')">取消</button>
      <button type="button" class="btn primary sm" :disabled="importing || selectedRows.length === 0" @click="importSelected">
        {{ importing ? "导入中…" : `一键导入 ${selectedRows.length} 个服务` }}
      </button>
    </template>
  </UiDialog>
</template>

<style scoped>
.m-desc { color: var(--muted); font-size: 13px; margin-bottom: 12px; }
.scan-path-row { display: flex; gap: 8px; margin-bottom: 12px; }
.scan-path-row .input { flex: 1; }

.mod-toolbar {
  display: flex; align-items: center; justify-content: space-between; gap: 10px;
  margin-bottom: 8px;
}
.mod-search-wrap {
  position: relative; flex: 1; max-width: 300px; display: flex; align-items: center;
}
.mod-search-icon {
  position: absolute; left: 9px; color: var(--faint); pointer-events: none;
}
.mod-search-input {
  width: 100%; height: 30px; padding: 0 26px 0 28px; border-radius: 7px;
  background: var(--bg); border: 1px solid var(--border); color: var(--text);
  font-size: 12px; font-family: inherit; outline: none; transition: border-color 0.14s;
}
.mod-search-input:focus { border-color: var(--blue); }
.mod-search-clear {
  position: absolute; right: 6px; width: 18px; height: 18px; border: none;
  border-radius: 4px; background: transparent; color: var(--faint);
  display: inline-flex; align-items: center; justify-content: center; cursor: pointer;
}
.mod-search-clear:hover { background: var(--hover); color: var(--text); }

.mod-filter-tabs {
  display: inline-flex; align-items: center; gap: 2px; padding: 2px;
  border-radius: 7px; background: var(--bg); border: 1px solid var(--border);
}
.filter-tab {
  height: 24px; padding: 0 9px; border-radius: 5px; border: none;
  background: transparent; color: var(--muted); font-size: 11.8px;
  font-family: inherit; cursor: pointer; display: inline-flex; align-items: center; gap: 4px;
  transition: background 0.14s, color 0.14s;
}
.filter-tab span { font-size: 11px; color: var(--faint); }
.filter-tab:hover { color: var(--text); }
.filter-tab.active {
  background: var(--cyan-dim); color: var(--blue); font-weight: 600;
}
.filter-tab.active span { color: var(--blue); }

.mod-table-wrap {
  border: 1px solid var(--border); border-radius: 10px;
  max-height: min(340px, 46vh); overflow-y: auto; background: var(--bg); margin-bottom: 12px;
}
.mod-table { width: 100%; border-collapse: separate; border-spacing: 0; font-size: 12.6px; }
.mod-table th {
  text-align: left; padding: 8px 10px; color: var(--faint); font-size: 11.5px; font-weight: 600;
  border-bottom: 1px solid var(--border); background: var(--elev);
  position: sticky; top: 0; z-index: 2; white-space: nowrap;
}
.mod-table td {
  padding: 7px 10px; border-bottom: 1px solid var(--border); vertical-align: middle;
}
.mod-table tbody tr {
  cursor: pointer; transition: background 0.12s;
}
.mod-table tbody tr:hover { background: var(--hover); }
.mod-table tbody tr.selected { background: rgba(37, 99, 235, 0.05); }
.mod-table tbody tr:last-child td { border-bottom: none; }
.mod-table tbody tr.dim td { opacity: 0.56; }
.col-check { width: 38px; text-align: center !important; padding-left: 12px !important; padding-right: 4px !important; }
.col-name { min-width: 220px; }
.col-type { width: 215px; white-space: nowrap; }
.col-port { width: 92px; text-align: center !important; }
.col-order { width: 82px; text-align: center !important; }
.type-tags { display: inline-flex; align-items: center; gap: 6px; flex-wrap: nowrap; white-space: nowrap; }
.mod-name { font-weight: 600; color: var(--text); line-height: 1.3; }
.mod-sub { font-size: 11px; color: var(--faint); margin-top: 2px; line-height: 1.25; }
.mod-empty-row { text-align: center; padding: 24px 12px !important; color: var(--faint); font-size: 12.5px; cursor: default; }
.mini-input {
  width: 72px; padding: 4px 7px; border-radius: 5px; font-size: 12px; text-align: center;
  background: var(--elev); border: 1px solid var(--border-light); color: var(--blue); outline: none;
}
.mini-input.order-input { width: 58px; }
.mini-input:focus { border-color: var(--blue); }
.scan-empty {
  border: 1px dashed var(--border-light); border-radius: 10px; padding: 28px 16px;
  text-align: center; color: var(--faint); font-size: 12.8px; margin-bottom: 12px;
}
.batch-box {
  background: var(--bg); border: 1px solid var(--border); border-radius: 10px; padding: 11px 14px;
}
.batch-title { font-size: 12px; font-weight: 700; color: var(--muted); margin-bottom: 8px; }
.batch-grid { display: grid; grid-template-columns: 1fr 0.7fr 1.5fr; gap: 10px; align-items: start; }
.preset-row { display: flex; flex-wrap: wrap; gap: 5px; margin-top: 6px; }
.preset-chip {
  padding: 2px 7px; border-radius: 5px; font-size: 11px; cursor: pointer; white-space: nowrap;
  background: var(--elev); border: 1px solid var(--border-light); color: var(--muted);
  font-family: inherit;
}
.preset-chip:hover { border-color: var(--blue); color: var(--text); }
.preset-chip.active { background: var(--cyan-dim); border-color: var(--border-accent); color: var(--blue); }
</style>
