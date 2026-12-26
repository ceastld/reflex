// 用本工程已锁定的 TypeScript 执行临时 JSX 夹具。替身只接收组件树，不显示窗口。
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdtempSync, readFileSync, rmSync, rmdirSync, writeFileSync} from 'node:fs';
import {dirname, join, resolve} from 'node:path';
import test from 'node:test';
import {fileURLToPath} from 'node:url';

const project = dirname(fileURLToPath(import.meta.url));
const runtime = resolve(project, '../../crates/omnitrigger-actions/runtime');
const read = name => readFileSync(join(runtime, name), 'utf8');
const source = ['desktop-api.js','browser-api.js','clipboard-history-api.js','process-capture-api.js',
  'actions-api.js','state-api.js','host.mjs'].map(read).join('\n');

async function run(entry, files, compiler = true) {
  const dir = mkdtempSync(join(project, '.jsx-'));
  const modules = {...files, 'host.mjs':source, 'ui.mjs':read('ui.mjs')};
  try {
    for (const [name, text] of Object.entries(modules)) writeFileSync(join(dir, name), text);
    const response = join(dir, 'response.json');
    const child = spawn(process.execPath, [join(dir, 'host.mjs')], {
      cwd:dir, windowsHide:true, timeout:15000, stdio:['pipe','ignore','inherit'],
    });
    child.stdin.write(JSON.stringify({
      api_version:1, invocation:{invocation_id:'1', binding_id:'2'}, input:{count:4},
      package_root:compiler ? project : dir, entry_path:join(dir, entry), timeout_ms:10000,
      response_path:response,
    }) + '\n');
    const [status] = await once(child, 'close');
    assert.equal(status, 0);
    return JSON.parse(readFileSync(response, 'utf8'));
  } finally {
    for (const name of [...Object.keys(modules), 'response.json', 'response.json.tmp']) {
      rmSync(join(dir, name), {force:true});
    }
    rmdirSync(dir);
  }
}

test('JSX 入口、相对模块与自动引入共用同一份 reflex/ui', async () => {
  const result = await run('main.jsx', {
    'main.jsx':`
      import {render, Stack} from 'reflex/ui';
      import {Counter} from './计数 页面.jsx';
      export default async function main(ctx) {
        const seen = [];
        const ui = {renderFrame({root, close}) {
          if (close) return {status:'closed'};
          const button = root.children[0];
          seen.push(button.children[0].text);
          if (seen.length > 2) throw Error('未收尾');
          return {status:'event', id:button.id};
        }};
        const count = await render({ui}, <Stack><Counter initial={ctx.input.count}/></Stack>);
        return {count, seen};
      }`,
    '计数 页面.jsx':`
      import {Button, close, useState} from 'reflex/ui';
      export function Counter({initial}) {
        const [n, set] = useState(initial);
        return <><Button onClick={() => n === initial ? set(n+1) : close(n)}>数值 {n}</Button></>;
      }`,
  });
  assert.equal(result.status, 'ok', result.error?.message);
  assert.deepEqual(result.output, {count:5, seen:['数值 4','数值 5']});
});

test('随包示例能选择、展开、取消一项并提交剩余选择', async () => {
  const example = resolve(project, '../../examples/actions/interactive-ui');
  assert.equal(readFileSync(join(example, 'ui.d.ts'), 'utf8').replaceAll('\r\n','\n'),
    read('ui.d.ts').replaceAll('\r\n','\n'));
  const result = await run('demo.mjs', {
    'main.jsx':readFileSync(join(example, 'main.jsx'), 'utf8'),
    'demo.mjs':`
      import main from './main.jsx';
      export default async function demo() {
        const labels = ['ILSpy / ilspycmd', '显示验证思路', 'ILSpy-MCP', 'ILSpy / ilspycmd', '确认选择'];
        const totals = [];
        let details = false;
        const result = await main({ui:{renderFrame({root, close}) {
          if (close) return {status:'closed'};
          const nodes = [];
          function walk(node) {
            nodes.push(node);
            node.children?.forEach(walk);
          }
          walk(root);
          const label = labels.shift();
          const control = nodes.find(item => item.id && item.children[0]?.text === label);
          if (!control) throw new Error('没有可用控件 ' + label);
          details ||= nodes.some(item => item.kind === 'Code');
          totals.push(nodes.find(item => item.kind === 'Pill').children[0].text);
          return {status:'event', id:control.id};
        }}});
        return {result, totals, details};
      }`,
  });
  assert.equal(result.status, 'ok', result.error?.message);
  assert.deepEqual(result.output.result, {track:'.NET / WPF', selected:['ILSpy-MCP']});
  assert.deepEqual(result.output.totals, [0,1,1,2,1].map(n => '已选 ' + n + ' / 3'));
  assert.equal(result.output.details, true);
});

test('JSX 语法错误定位到相对模块源文件', async () => {
  const result = await run('main.mjs', {
    'main.mjs':"import './bad.jsx'; export default () => false;",
    'bad.jsx':'export function Broken() {\n  return <Text></Stack>;\n}',
  });
  assert.equal(result.error.code, 'jsx_compile');
  assert.match(result.error.message, /bad\.jsx:2:\d+/);
});

test('JSX 执行异常保留作者行号', async () => {
  const result = await run('main.jsx', {
    'main.jsx':`import {Text} from 'reflex/ui';
export default function main() {
  const content = <Text>示例</Text>;
  throw new Error('test-location');
}`,
  });
  assert.match(result.error.message, /main\.jsx:4:\d+/);
});

test('缺失编译器不向上借用父工程依赖，也不影响普通 JS 导入', async () => {
  const jsx = await run('main.jsx', {'main.jsx':'export default () => <Text/>'}, false);
  assert.equal(jsx.error.code, 'jsx_unavailable');
  const js = await run('main.mjs', {
    'main.mjs':"import {Stack} from 'reflex/ui'; export default () => typeof Stack;",
  }, false);
  assert.equal(js.output, 'function');
});

test('无效 Unicode 和超过 48 KiB 的界面帧在连接前拒绝', async () => {
  const result = await run('main.mjs', {
    'main.mjs':`
      import {Text, createElement, render} from 'reflex/ui';
      export default async ctx => {
        const errors = [];
        for (const text of ['\\ud800', '文'.repeat(16384)]) {
          try { await render(ctx, createElement(Text, null, text)); }
          catch (e) { errors.push([e.code, e.method, e.effectState]); }
        }
        return errors;
      }`,
  });
  assert.deepEqual(result.output, Array(2).fill(['invalid_input', 'ui.render_frame', 'not_started']));
});
