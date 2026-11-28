import test from 'node:test';
import assert from 'node:assert/strict';
import {updateProgress,updateInstallationCopy} from '../src/update-model.ts';
import {reportMessage} from '../src/legacy-messages.ts';
import {mockIPC, mockWindows} from '@tauri-apps/api/mocks';
import {installMacUpdateMenu} from '../src/mac-update-menu.ts';

test('the Mac application menu opens the manual check from a minimized window', async t => {
  globalThis.window = {crypto: globalThis.crypto};
  t.after(() => { delete globalThis.window; });
  mockWindows('main');
  const calls = [];
  let item;
  mockIPC((command, args) => {
    calls.push(command);
    switch (command) {
      case 'plugin:menu|create_default': return [1, 'menu'];
      case 'plugin:menu|items': return [[2, 'app', 'Submenu'], [3, 'edit', 'Submenu']];
      case 'plugin:menu|insert':
        assert.equal(args.rid, 2);
        assert.equal(args.position, 1);
        [item] = args.items;
        assert.equal(item.text, 'Check for Updates…');
        return;
      case 'plugin:menu|set_as_app_menu': return null;
      case 'plugin:window|is_minimized': return true;
      case 'plugin:window|unminimize':
      case 'plugin:window|set_focus': return;
      default: assert.fail(command);
    }
  });
  await installMacUpdateMenu(() => calls.push('manual check'));
  assert.equal(calls.at(-1), 'plugin:menu|set_as_app_menu');
  await item.handler.onmessage('activate');
  assert.deepEqual(calls.slice(-4), [
    'plugin:window|is_minimized', 'plugin:window|unminimize', 'plugin:window|set_focus', 'manual check'
  ]);
});

test('Mac update consent describes app replacement while Windows retains portable installer warning',()=>{
  const mac=updateInstallationCopy(false), windows=updateInstallationCopy(true);
  assert.match(mac.body,/Applications/);
  assert.match(mac.body,/replaces this Roomit app/);
  assert.doesNotMatch(mac.body,/EXE|runs an installer/);
  assert.match(windows.body,/will not replace that file/);
});

test('download progress handles missing totals, measured zero and complete downloads',()=>{
  assert.equal(updateProgress(0,100),0);
  assert.equal(updateProgress(50,200),25);
  assert.equal(updateProgress(200,200),100);
  for(const [done,total]of [[5,null],[5,0],[-1,10],[10,5],[NaN,100],[5,Infinity]])assert.equal(updateProgress(done,total),null);
});

test('old generated report explanations are displayed in English without changing suffix paths',()=>{
  assert.equal(reportMessage('AI aracına ait geçmiş, ayar veya proje verileri içerebilir; cache kabul edilmez.'),'May contain AI history, settings, or project data. Not classified as cache.');
  assert.equal(reportMessage('Disk listesi alınamadı: G:\\Arşiv'),'Could not load disks: G:\\Arşiv');
  assert.equal(reportMessage('Already English'),'Already English');
  assert.equal(reportMessage('Disk/klasör taranamadı: G:\\Arşiv: Access denied'),'Could not scan disk/folder: G:\\Arşiv: Access denied');
});
