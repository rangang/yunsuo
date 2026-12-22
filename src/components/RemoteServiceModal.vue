<script setup lang="ts">
import { reactive, ref } from "vue";
import { api } from "@/ipc";
import type {
  RemoteService,
  RemoteServiceInput,
  RemoteServiceMatchType,
  ServiceCategory,
} from "@/ipc/types";
import UiDialog from "@/components/ui/UiDialog.vue";
import UiSelect, { type SelectOption } from "@/components/ui/UiSelect.vue";

const matchTypeOptions: SelectOption[] = [
  { label: "Systemd 服务名", value: "systemd" },
  { label: "进程命令行关键字", value: "keyword" },
  { label: "监听端口号", value: "port" },
];

export interface RemoteServicePrefill {
  name?: string;
  category?: ServiceCategory;
  match_type?: RemoteServiceMatchType;
  match_value?: string;
  start_command?: string;
  stop_command?: string;
  restart_command?: string;
  log_path?: string;
  work_dir?: string;
}

const props = defineProps<{
  serverId: number;
  service: RemoteService | null;
  prefill?: RemoteServicePrefill | null;
}>();
const emit = defineEmits<{ (e: "close"): void; (e: "saved", svc: RemoteService): void }>();

const categories: { value: ServiceCategory; label: string }[] = [
  { value: "nginx", label: "Nginx" },
  { value: "nacos", label: "Nacos" },
  { value: "java", label: "Java" },
  { value: "python", label: "Python" },
  { value: "node", label: "Node / 前端" },
  { value: "database", label: "数据库 / 中间件" },
  { value: "other", label: "其他" },
];

const form = reactive({
  name: props.service?.name ?? props.prefill?.name ?? "",
  category: (props.service?.category ?? props.prefill?.category ?? "java") as ServiceCategory,
  match_type: (props.service?.match_type ?? props.prefill?.match_type ?? "keyword") as RemoteServiceMatchType,
  match_value: props.service?.match_value ?? props.prefill?.match_value ?? "",
  work_dir: props.service?.work_dir ?? props.prefill?.work_dir ?? "",
  start_command: props.service?.start_command ?? props.prefill?.start_command ?? "",
  stop_command: props.service?.stop_command ?? props.prefill?.stop_command ?? "",
  restart_command: props.service?.restart_command ?? props.prefill?.restart_command ?? "",
  log_path: props.service?.log_path ?? props.prefill?.log_path ?? "",
  sort_order: props.service?.sort_order ?? 0,
});

const saving = ref(false);
const error = ref("");

async function save() {
  error.value = "";
  if (!form.name.trim()) {
    error.value = "请填写服务名称";
    return;
  }
  if (!form.match_value.trim()) {
    error.value = "请填写状态匹配值（systemd 单元名、进程关键字或监听端口）";
    return;
  }
  if (form.match_type === "port") {
    const port = Number(form.match_value.trim());
    if (!Number.isInteger(port) || port < 1 || port > 65535) {
      error.value = "监听端口必须是 1~65535 之间的整数";
      return;
    }
  }
  saving.value = true;
  const input: RemoteServiceInput = {
    id: props.service?.id,
    server_id: props.serverId,
    name: form.name.trim(),
    category: form.category,
    match_type: form.match_type,
    match_value: form.match_value.trim(),
    start_command: form.start_command.trim(),
    stop_command: form.stop_command.trim(),
    restart_command: form.restart_command.trim(),
    log_path: form.log_path.trim(),
    work_dir: form.work_dir.trim(),
    sort_order: Number(form.sort_order) || 0,
  };
  try {
    const saved = await api.saveRemoteService(input);
    emit("saved", saved);
    emit("close");
  } catch (e) {
    error.value = String(e);
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <UiDialog :title="service ? '编辑固定服务' : '添加固定常用服务'" width="580px" @close="emit('close')">
    <div class="form-grid">
        <div class="field">
          <label>服务名称 <span class="req">*</span></label>
          <input v-model="form.name" class="input" placeholder="如：Nacos / order-service / Nginx" />
        </div>
        <div class="field">
          <label>服务分类</label>
          <UiSelect
            :model-value="form.category"
            :options="categories"
            width="100%"
            @update:model-value="(v) => { if (typeof v === 'string') form.category = v as ServiceCategory; }"
          />
        </div>
        <div class="field">
          <label>状态匹配方式</label>
          <UiSelect
            :model-value="form.match_type"
            :options="matchTypeOptions"
            width="100%"
            @update:model-value="(v) => { if (typeof v === 'string') form.match_type = v as RemoteServiceMatchType; }"
          />
        </div>
        <div class="field">
          <label>匹配值 <span class="req">*</span></label>
          <input
            v-model="form.match_value"
            class="input mono"
            :placeholder="
              form.match_type === 'systemd'
                ? 'nginx.service'
                : form.match_type === 'port'
                  ? '8848'
                  : 'order-service.jar'
            "
          />
        </div>
        <div class="field full">
          <label>工作目录（可选）</label>
          <input v-model="form.work_dir" class="input mono" placeholder="/opt/order-service（执行下方自定义命令前自动 cd）" />
        </div>
        <div class="field full">
          <label>启动命令（{{ form.match_type === "systemd" ? "留空默认 systemctl start" : "可选" }}）</label>
          <input
            v-model="form.start_command"
            class="input mono"
            placeholder="如：nohup java -jar app.jar </dev/null >/opt/app/app.log 2>&1 &"
          />
          <div class="hint">后台进程请务必重定向输入输出（如 &lt;/dev/null &gt;app.log 2&gt;&amp;1 &amp;），防止 SSH 通道等待阻塞</div>
        </div>
        <div class="field full">
          <label>停止命令（{{ form.match_type === "systemd" ? "留空默认 systemctl stop" : "可选" }}）</label>
          <input v-model="form.stop_command" class="input mono" placeholder="如：sh /opt/nacos/bin/shutdown.sh（留空则单进程时走优雅停止）" />
        </div>
        <div class="field full">
          <label>重启命令（可选）</label>
          <textarea
            v-model="form.restart_command"
            class="input mono"
            rows="3"
            placeholder="留空时：systemd 自动走 systemctl restart；否则依次执行停止+启动"
          ></textarea>
        </div>
        <div class="field full">
          <label>日志路径（可选 · 预留给远程日志查看）</label>
          <input v-model="form.log_path" class="input mono" placeholder="如：/opt/order-service/logs/app.log 或 journalctl:order-service" />
        </div>
      </div>
      <div v-if="error" style="margin-top: 12px; padding: 8px 12px; border-radius: 7px; font-size: 12px; background: var(--red-dim); color: var(--red)">{{ error }}</div>
    <template #footer>
      <button class="btn ghost sm" @click="emit('close')">取消</button>
      <button class="btn primary sm" :disabled="saving" @click="save">{{ saving ? "保存中…" : "保存" }}</button>
    </template>
  </UiDialog>
</template>
