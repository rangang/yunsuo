<script setup lang="ts">
import { computed, reactive, ref } from "vue";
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

const batch = reactive({
  groupName: "",
  springProfile: "dev",
  jvmArgs: "-Xms64m -Xmx384m",
  autoBuildCmd: true,
});

const JVM_PRESETS = [
  { label: "极致 192M (懒加载)", value: "-Xms32m -Xmx192m -Dspring.main.lazy-initialization=true" },
  { label: "极省 256M", value: "-Xms64m -Xmx256m" },
  { label: "推荐 384M", value: "-Xms64m -Xmx384m" },
  { label: "充裕 512M", value: "-Xms128m -Xmx512m" },
];

const selectedRows = computed(() => rows.value.filter((r) => r.selected));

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
  <UiDialog width="760px" @close="emit('close')">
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

      <div v-if="rows.length > 0" class="mod-table-wrap">
        <table class="mod-table">
          <thead>
            <tr>
              <th style="width: 38px"></th>
              <th>子模块名称</th>
              <th style="width: 140px">类型识别</th>
              <th style="width: 96px">端口</th>
              <th style="width: 82px">启动顺序</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="r in rows" :key="r.module_path || r.name" :class="{ dim: !r.selected && !r.is_bootable }">
              <td>
                <UiCheckbox v-model="r.selected" />
              </td>
              <td>
                <div class="mod-name">{{ r.name }}</div>
                <div class="mod-sub mono">{{ r.module_path ? `${r.module_path}/pom.xml` : "pom.xml" }}</div>
              </td>
              <td>
                <span class="tag" :class="r.is_bootable ? 'green' : 'gray'">{{ r.reason }}</span>
                <span v-if="r.alreadyImported" class="tag yellow" style="margin-left: 5px">已导入</span>
              </td>
              <td>
                <input v-model="r.portText" class="mini-input mono" placeholder="自动" />
              </td>
              <td>
                <input v-model.number="r.sortOrder" type="number" min="0" class="mini-input mono" style="width: 56px; text-align: center" />
              </td>
            </tr>
          </tbody>
        </table>
      </div>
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
        <div style="margin-top: 12px">
          <UiCheckbox v-model="batch.autoBuildCmd">
            <span>「编译并重启」自动生成前置命令：<code class="mono" style="color: var(--cyan)">mvn install -pl &lt;模块&gt; -am -DskipTests</code></span>
          </UiCheckbox>
        </div>
      </div>

      <div v-if="error" style="margin-top: 12px; padding: 8px 12px; border-radius: 7px; font-size: 12px; background: var(--red-dim); color: var(--red)">{{ error }}</div>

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
.scan-modal { width: 760px; max-width: 92vw; }
.m-desc { color: var(--muted); font-size: 13px; margin-bottom: 14px; }
.scan-path-row { display: flex; gap: 8px; margin-bottom: 14px; }
.scan-path-row .input { flex: 1; }
.mod-table-wrap {
  border: 1px solid var(--border); border-radius: 10px;
  max-height: 260px; overflow-y: auto; background: var(--bg); margin-bottom: 14px;
}
.mod-table { width: 100%; border-collapse: collapse; font-size: 12.8px; }
.mod-table th {
  text-align: left; padding: 8px 10px; color: var(--faint); font-size: 11.5px;
  border-bottom: 1px solid var(--border); background: var(--panel); position: sticky; top: 0;
}
.mod-table td { padding: 8px 10px; border-bottom: 1px solid var(--border); vertical-align: middle; }
.mod-table tr:last-child td { border-bottom: none; }
.mod-table tr.dim td { opacity: 0.58; }
.mod-name { font-weight: 600; color: var(--text); }
.mod-sub { font-size: 11px; color: var(--faint); margin-top: 2px; }
.mini-input {
  width: 72px; padding: 4px 7px; border-radius: 5px; font-size: 12px;
  background: var(--elev); border: 1px solid var(--border-light); color: var(--blue); outline: none;
}
.mini-input:focus { border-color: var(--blue); }
.chk { width: 15px; height: 15px; accent-color: var(--blue-deep); cursor: pointer; }
.scan-empty {
  border: 1px dashed var(--border-light); border-radius: 10px; padding: 28px 16px;
  text-align: center; color: var(--faint); font-size: 12.8px; margin-bottom: 14px;
}
.batch-box {
  background: var(--bg); border: 1px solid var(--border); border-radius: 10px; padding: 13px 15px;
}
.batch-title { font-size: 12px; font-weight: 700; color: var(--muted); margin-bottom: 10px; }
.batch-grid { display: grid; grid-template-columns: 1fr 0.9fr 1.2fr; gap: 10px; }
.batch-check {
  display: flex; align-items: center; gap: 8px; margin-top: 12px;
  font-size: 12px; color: var(--muted); cursor: pointer;
}
.preset-row { display: flex; flex-wrap: wrap; gap: 5px; margin-top: 6px; }
.preset-chip {
  padding: 2px 7px; border-radius: 5px; font-size: 11px; cursor: pointer;
  background: var(--elev); border: 1px solid var(--border-light); color: var(--muted);
  font-family: inherit;
}
.preset-chip:hover { border-color: var(--blue); color: var(--text); }
.preset-chip.active { background: var(--cyan-dim); border-color: var(--border-accent); color: var(--blue); }
</style>
