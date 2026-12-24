<script setup lang="ts">
import { computed, reactive, ref } from "vue";
import { api, pickDirectory } from "@/ipc";
import { isMac } from "@/platform";
import type { LocalRunMode, LocalService, LocalServiceInput } from "@/ipc/types";
import { useDialogs } from "@/stores/dialogs";
import UiDialog from "@/components/ui/UiDialog.vue";

const props = defineProps<{
  service: LocalService | null;
  defaultGroupName?: string;
}>();
const emit = defineEmits<{ (e: "close"): void; (e: "saved"): void; (e: "deleted"): void }>();
const dialogs = useDialogs();

const form = reactive({
  name: props.service?.name ?? "",
  group_name: props.service?.group_name ?? props.defaultGroupName ?? "",
  work_dir: props.service?.work_dir ?? "",
  module_path: props.service?.module_path ?? "",
  run_mode: (props.service?.run_mode ?? "maven") as LocalRunMode,
  build_command: props.service?.build_command ?? "",
  run_command: props.service?.run_command ?? "",
  spring_profile: props.service?.spring_profile ?? "dev",
  jvm_args: props.service?.jvm_args ?? "-Xms64m -Xmx384m",
  env_vars: props.service?.env_vars ?? "",
  port: props.service?.port ? String(props.service.port) : "",
  jdwp_port: props.service?.jdwp_port ? String(props.service.jdwp_port) : "",
  sort_order: String(props.service?.sort_order ?? 1),
});

const saving = ref(false);
const error = ref("");

const JVM_PRESETS = [
  { label: "极致 192M (懒加载)", value: "-Xms32m -Xmx192m -Dspring.main.lazy-initialization=true" },
  { label: "极省 256M", value: "-Xms64m -Xmx256m" },
  { label: "推荐 384M", value: "-Xms64m -Xmx384m" },
  { label: "充裕 512M", value: "-Xms128m -Xmx512m" },
];

/** 实时预览最终拼接的启动命令，逻辑与后端 runner::compose_run_command 保持一致 */
const commandPreview = computed(() => {
  const custom = form.run_command.trim();
  const mod = form.module_path.trim();
  const profile = form.spring_profile.trim();
  const jdwp = parseInt(form.jdwp_port, 10) || 0;
  let jvm = form.jvm_args.trim();
  if (form.run_mode === "maven" || form.run_mode === "jar") {
    if (!jvm.includes("file.encoding")) {
      jvm = `${jvm ? jvm + " " : ""}-Dfile.encoding=UTF-8`;
    }
    if (!jvm.includes("ActiveProcessorCount")) {
      jvm = `${jvm ? jvm + " " : ""}-XX:ActiveProcessorCount=2`;
    }
    if (!jvm.includes("TieredStopAtLevel") && !jvm.includes("TieredCompilation")) {
      jvm = `${jvm ? jvm + " " : ""}-XX:TieredStopAtLevel=1`;
    }
    if (!jvm.includes("CICompilerCount")) {
      jvm = `${jvm ? jvm + " " : ""}-XX:CICompilerCount=2`;
    }
    if (!jvm.includes("ReservedCodeCacheSize")) {
      jvm = `${jvm ? jvm + " " : ""}-XX:ReservedCodeCacheSize=32m`;
    }
    const hasCustomGc = ["UseSerialGC", "UseG1GC", "UseZGC", "UseParallelGC", "UseShenandoahGC", "UseConcMarkSweepGC"].some((f) => jvm.includes(f));
    if (!hasCustomGc) {
      jvm = `${jvm ? jvm + " " : ""}-XX:+UseSerialGC`;
    }
    if (!jvm.includes("NewRatio")) {
      jvm = `${jvm ? jvm + " " : ""}-XX:NewRatio=4`;
    }
    if (!jvm.includes("MinHeapFreeRatio")) {
      jvm = `${jvm ? jvm + " " : ""}-XX:MinHeapFreeRatio=10`;
    }
    if (!jvm.includes("MaxHeapFreeRatio")) {
      jvm = `${jvm ? jvm + " " : ""}-XX:MaxHeapFreeRatio=30`;
    }
    if (!jvm.includes("-Xss") && !jvm.includes("ThreadStackSize")) {
      jvm = `${jvm ? jvm + " " : ""}-Xss384k`;
    }
    if (!jvm.includes("io.netty.allocator.numHeapArenas")) {
      jvm = `${jvm ? jvm + " " : ""}-Dio.netty.allocator.numHeapArenas=1`;
    }
    if (!jvm.includes("io.netty.allocator.numDirectArenas")) {
      jvm = `${jvm ? jvm + " " : ""}-Dio.netty.allocator.numDirectArenas=1`;
    }
    if (!jvm.includes("io.netty.allocator.maxOrder")) {
      jvm = `${jvm ? jvm + " " : ""}-Dio.netty.allocator.maxOrder=7`;
    }
    if (!jvm.includes("io.netty.allocator.useCacheForAllThreads")) {
      jvm = `${jvm ? jvm + " " : ""}-Dio.netty.allocator.useCacheForAllThreads=false`;
    }
    if (!jvm.includes("spring.jmx.enabled")) {
      jvm = `${jvm ? jvm + " " : ""}-Dspring.jmx.enabled=false`;
    }
    if (!jvm.includes("server.tomcat.threads.max")) {
      jvm = `${jvm ? jvm + " " : ""}-Dserver.tomcat.threads.max=20`;
    }
    if (!jvm.includes("server.tomcat.threads.min-spare")) {
      jvm = `${jvm ? jvm + " " : ""}-Dserver.tomcat.threads.min-spare=2`;
    }
  }
  if (jdwp > 0 && !jvm.includes("jdwp")) {
    jvm = `${jvm ? jvm + " " : ""}-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=*:${jdwp}`;
  }

  if (form.run_mode === "maven") {
    if (!custom) {
      const profileArg = profile ? ` --spring.profiles.active=${profile}` : "";
      return `java ${jvm} @target/.yunsuo-run.argfile <MainClass>${profileArg}（单 JVM 省内存直启，JDK 9+ 自动生效）`;
    }
    let cmd = custom;
    if (profile && !cmd.includes("spring-boot.run.profiles")) {
      cmd += ` -Dspring-boot.run.profiles=${profile}`;
    }
    if (jvm && !cmd.includes("spring-boot.run.jvmArguments")) {
      cmd += ` -Dspring-boot.run.jvmArguments="${jvm}"`;
    }
    return cmd;
  }
  if (form.run_mode === "jar") {
    if (custom.startsWith("java ") || custom.startsWith('"java"')) return custom;
    const jar = custom || (mod ? `${mod}/target/*.jar` : "target/*.jar");
    const parts = ["java"];
    if (jvm) parts.push(jvm);
    parts.push("-jar", jar);
    if (profile) parts.push(`--spring.profiles.active=${profile}`);
    return parts.join(" ");
  }
  return custom || "（请填写自定义启动命令，如 npm run dev）";
});

function setMode(mode: LocalRunMode) {
  const prev = form.run_mode;
  form.run_mode = mode;
  // 切换模式时清理其他模式残留的自定义命令，避免误执行
  if (mode === "maven" && prev !== "maven") {
    form.run_command = "";
    if (!form.build_command && form.module_path.trim()) {
      form.build_command = `mvn install -pl ${form.module_path.trim()} -am -DskipTests`;
    }
  } else if (mode === "jar" && prev === "custom") {
    form.run_command = "";
  } else if (mode === "custom" && !form.run_command) {
    form.run_command = "npm run dev";
  }
}

async function browseDir() {
  const dir = await pickDirectory();
  if (!dir) return;
  form.work_dir = dir;
  const folderName = dir.split(/[\\/]/).filter(Boolean).pop() ?? "";
  if (!form.name && folderName) form.name = folderName;
  if (!form.group_name && folderName) form.group_name = folderName;
}

async function save() {
  error.value = "";
  if (!form.name.trim() || !form.work_dir.trim()) {
    error.value = "请填写服务名称和工作目录";
    return;
  }
  if (form.run_mode === "custom" && !form.run_command.trim()) {
    error.value = "自定义模式下请填写启动命令";
    return;
  }
  const port = parseInt(form.port, 10) || 0;
  const jdwpPort = parseInt(form.jdwp_port, 10) || 0;
  if (port < 0 || port > 65535 || jdwpPort < 0 || jdwpPort > 65535) {
    error.value = "端口号必须在 0 ~ 65535 之间";
    return;
  }
  saving.value = true;
  const input: LocalServiceInput = {
    id: props.service?.id,
    name: form.name.trim(),
    group_name: form.group_name.trim(),
    work_dir: form.work_dir.trim(),
    module_path: form.module_path.trim(),
    run_mode: form.run_mode,
    build_command: form.build_command.trim(),
    run_command: form.run_command.trim(),
    spring_profile: form.spring_profile.trim(),
    jvm_args: form.jvm_args.trim(),
    env_vars: form.env_vars.trim(),
    port,
    jdwp_port: jdwpPort,
    sort_order: parseInt(form.sort_order, 10) || 0,
  };
  try {
    await api.saveLocalService(input);
    emit("saved");
    emit("close");
  } catch (e) {
    error.value = String(e);
  } finally {
    saving.value = false;
  }
}

async function remove() {
  if (!props.service) return;
  const ok = await dialogs.confirm(
    `确定删除「${props.service.name}」？若正在运行将同时停止其进程。`,
    { title: "删除本地服务", danger: true },
  );
  if (!ok) return;
  try {
    await api.deleteLocalService(props.service.id);
    emit("deleted");
    emit("close");
  } catch (e) {
    error.value = String(e);
  }
}
</script>

<template>
  <UiDialog width="720px" @close="emit('close')">
    <template #header>
      <div style="display: flex; align-items: center; gap: 10px">
        <span class="ui-dialog-title">{{ service ? "编辑本地服务" : "添加本地服务" }}</span>
        <span v-if="service" class="tag blue">{{ service.name }}</span>
      </div>
    </template>
    <div class="m-desc">配置本地启动命令、JVM 参数与端口检测，支持一键「编译并重启」</div>

      <div class="mode-tabs">
        <button type="button" class="mode-tab" :class="{ active: form.run_mode === 'maven' }" @click="setMode('maven')">
          <b>Maven 快启（推荐）</b>
          <span>单 JVM 直启 · 省内存</span>
        </button>
        <button type="button" class="mode-tab" :class="{ active: form.run_mode === 'jar' }" @click="setMode('jar')">
          <b>打包运行 JAR</b>
          <span>先打包再 java -jar 运行</span>
        </button>
        <button type="button" class="mode-tab" :class="{ active: form.run_mode === 'custom' }" @click="setMode('custom')">
          <b>自定义命令</b>
          <span>前端 / Python / Go 通用</span>
        </button>
      </div>

      <div class="form-grid" style="gap: 12px 18px">
        <div class="field">
          <label>服务名称 <span class="req">*</span></label>
          <input v-model="form.name" class="input" placeholder="如：app-gateway" />
        </div>
        <div class="field">
          <label>所属分组</label>
          <input v-model="form.group_name" class="input" placeholder="如：my-cloud（用于整组启停）" />
        </div>

        <div class="field full">
          <label>工作目录（父项目根目录）<span class="req">*</span></label>
          <div class="input-wrap">
            <input v-model="form.work_dir" class="input mono" :placeholder="isMac ? '/Users/you/projects/my-cloud' : 'D:\\projects\\my-cloud'" />
            <button type="button" class="btn ghost sm" @click="browseDir">选择目录</button>
          </div>
        </div>

        <template v-if="form.run_mode !== 'custom'">
          <div class="field">
            <label>Maven 子模块（-pl，单体可留空）</label>
            <input v-model="form.module_path" class="input mono" placeholder="如：app-gateway" />
          </div>
          <div class="field">
            <label>Spring Profile</label>
            <input v-model="form.spring_profile" class="input mono" placeholder="dev" />
          </div>
        </template>

        <div v-if="form.run_mode === 'custom' || form.run_mode === 'jar'" class="field full">
          <label>{{ form.run_mode === "jar" ? "JAR 路径或完整 java 命令" : "启动命令" }} <span v-if="form.run_mode === 'custom'" class="req">*</span></label>
          <input
            v-model="form.run_command"
            class="input mono"
            :placeholder="form.run_mode === 'jar' ? 'app-gateway/target/app-gateway.jar' : 'npm run dev'"
          />
        </div>

        <div class="field">
          <label>目标端口（用于占用检测与释放）</label>
          <input v-model="form.port" class="input mono" placeholder="8080" />
        </div>
        <div v-if="form.run_mode !== 'custom'" class="field">
          <label>JDWP 远程调试端口（留空关闭）</label>
          <input v-model="form.jdwp_port" class="input mono" placeholder="如：5005" />
        </div>
        <div v-else class="field">
          <label>组内启动顺序（数字越小越先启动）</label>
          <input v-model="form.sort_order" class="input mono" placeholder="1" />
        </div>

        <template v-if="form.run_mode !== 'custom'">
          <div class="field">
            <label>JVM 参数</label>
            <input v-model="form.jvm_args" class="input mono" placeholder="-Xms64m -Xmx384m" />
            <div class="preset-row">
              <button
                v-for="p in JVM_PRESETS"
                :key="p.value"
                type="button"
                class="preset-chip"
                :class="{ active: form.jvm_args.trim() === p.value }"
                @click="form.jvm_args = p.value"
              >
                {{ p.label }}
              </button>
            </div>
          </div>
          <div class="field">
            <label>组内启动顺序（数字越小越先启动）</label>
            <input v-model="form.sort_order" class="input mono" placeholder="1" />
          </div>
        </template>

        <div class="field full">
          <label>前置编译命令（点「编译并重启」时先执行，可选）</label>
          <input
            v-model="form.build_command"
            class="input mono"
            placeholder="如：mvn install -pl app-gateway -am -DskipTests"
          />
        </div>

        <div class="field full">
          <label>环境变量（每行 KEY=VALUE，可选）</label>
          <textarea
            v-model="form.env_vars"
            class="input mono"
            rows="2"
            placeholder="NACOS_SERVER_ADDR=127.0.0.1:8848"
            style="resize: vertical; line-height: 1.55"
          ></textarea>
        </div>

        <div class="field full">
          <label>最终启动命令预览</label>
          <div class="cmd-preview">{{ commandPreview }}</div>
        </div>
      </div>

      <div v-if="error" style="margin-top: 12px; padding: 8px 12px; border-radius: 7px; font-size: 12px; background: var(--red-dim); color: var(--red)">{{ error }}</div>

    <template #footer>
      <button v-if="service" type="button" class="btn danger-ghost sm" style="margin-right: auto" @click="remove">删除服务</button>
      <button type="button" class="btn ghost sm" @click="emit('close')">取消</button>
      <button type="button" class="btn primary sm" :disabled="saving" @click="save">
        {{ saving ? "保存中…" : "保存配置" }}
      </button>
    </template>
  </UiDialog>
</template>

<style scoped>
.cfg-modal { width: 720px; max-width: 92vw; }
.m-desc { color: var(--muted); font-size: 13px; margin-bottom: 16px; }
.mode-tabs { display: flex; gap: 8px; margin-bottom: 16px; }
.mode-tab {
  flex: 1; text-align: left; padding: 9px 12px; border-radius: 8px;
  background: var(--elev); border: 1px solid var(--border-light);
  color: var(--muted); cursor: pointer; font-family: inherit;
}
.mode-tab:hover { border-color: var(--blue); }
.mode-tab.active { background: var(--cyan-dim); border-color: var(--border-accent); color: var(--text); }
.mode-tab b { display: block; font-size: 13px; margin-bottom: 2px; }
.mode-tab span { font-size: 11px; color: var(--faint); }
.mode-tab.active span { color: var(--blue); }
.cmd-preview {
  background: var(--term); border: 1px solid var(--border); border-radius: 8px;
  padding: 9px 12px; font-family: var(--mono); font-size: 11.8px; color: var(--blue);
  line-height: 1.55; word-break: break-all; user-select: text;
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
