<script setup lang="ts">
import { computed, ref } from 'vue'
import Keycap from './Keycap.vue'

const samples = [
  { name: '切换标签页', prompt: '在浏览器里，按住侧键滚动就能切换标签页。', scope: 'Chrome · Edge · Firefox', keys: ['侧键 1', '滚轮 ↑'], result: '上一标签页', output: 'Ctrl + Shift + Tab' },
  { name: '移动光标', prompt: '打字时按住 CapsLock，用 J 键把光标向左移。', scope: '所有应用', keys: ['CapsLock', 'J'], result: '光标向左', output: '←' },
  { name: '调节音量', prompt: '鼠标移到屏幕顶部，上滚增加 5% 音量。', scope: '屏幕上边缘', keys: ['顶部', '滚轮 ↑'], result: '增加音量', output: '+5%' },
]
const index = ref(0)
const item = computed(() => samples[index.value])
const state = ref<'review' | 'tested' | 'saved'>('review')
function select(i: number) {
  index.value = i
  state.value = 'review'
}
</script>

<template>
  <div class="reflex-demo">
    <div class="bar"><strong>Reflex</strong><span>交互示例 · 仅在此页模拟</span></div>
    <div class="options">
      <button v-for="(sample,i) in samples" :key="sample.name" :aria-pressed="i===index" @click="select(i)">{{ sample.name }}</button>
    </div>
    <p class="request">{{ item.prompt }}</p>
    <div class="preview" aria-live="polite">
      <div class="bar">
        <b>{{ item.result }}</b>
        <span>{{ item.scope }}</span>
      </div>
      <div class="chord">
        <Keycap :pressed="state === 'tested'">{{ item.keys[0] }}</Keycap> +
        <Keycap :pressed="state === 'tested'">{{ item.keys[1] }}</Keycap>
        <span>→</span> <strong>{{ item.output }}</strong>
      </div>
      <p>{{ state === 'review' ? '核对组合和范围，再试按一次。' : state === 'tested' ? '组合已匹配，试按不会执行动作。' : '已模拟保存。桌面版会在本机监听这个组合。' }}</p>
    </div>
    <div class="footer">
      <button v-if="state !== 'review'" @click="state = 'review'">{{ state === 'saved' ? '撤销更改' : '重置' }}</button>
      <button v-if="state !== 'saved'" class="primary" @click="state = state === 'review' ? 'tested' : 'saved'">{{ state === 'review' ? '模拟试按' : '模拟保存' }}</button>
    </div>
  </div>
</template>

<style scoped>
.reflex-demo {
  padding: clamp(16px, 4vw, 30px);
  background: linear-gradient(135deg, #1c222d, #101318 74%);
  border: 1px solid #343d4a;
  box-shadow: 0 32px 90px #0006;
  border-radius: 22px;
  color: #f4f7ff;
}
.bar, .options, .footer, .chord { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
.bar { justify-content: space-between; font-size: 17px; }
.bar span, .preview p { color: #aebacd; font-size: 13px; }
.options { margin-top: 24px; gap: 6px; }
button { padding: 8px 12px; border-radius: 8px; font-size: 14px; font-weight: 550; color: #bdc7d7; background: #252b35; }
button:hover, button[aria-pressed="true"] { color: #cce4ff; background: #294362; }
button:focus-visible { outline: 2px solid #96e9dd; outline-offset: 3px; }
.request { margin: 20px 0; font-size: 17px; line-height: 1.65; }
.preview { padding: 18px; background: #0d1016; border-radius: 12px; border: 1px solid #333e50; }
.chord { margin: 20px 0; font-size: 14px; color: #9faabc; }
.chord strong { color: #8ce3cb; }
.preview p { margin: 0; }
.footer { margin-top: 18px; justify-content: flex-end; }
.primary { background: #96e9dd; color: #08231f; }
.primary:hover { background: #b9f4eb; color: #08231f; }
@media(max-width: 500px) {
  .options button { font-size: 13px; padding: 8px; }
  .request { font-size: 16px; }
}
</style>
