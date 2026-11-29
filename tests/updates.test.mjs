import test from 'node:test';
import assert from 'node:assert/strict';
import {updateProgress,updateInstallationCopy} from '../src/update-model.ts';
import {reportMessage} from '../src/legacy-messages.ts';
import {mockIPC, mockWindows} from '@tauri-apps/api/mocks';
import {installMacUpdateMenu} from '../src/mac-update-menu.ts';
import {installUpdates} from '../src/updates.ts';

test('automatic checks announce a new release and clear its notice if withdrawn', async t => {
  const elements = new Map();
  globalThis.window = {crypto: globalThis.crypto};
  globalThis.isTauri = true;
  globalThis.document = {
    hidden: false,
    getElementById(id) {
      if (!elements.has(id)) elements.set(id, {hidden:true, textContent:'', addEventListener() {}});
      return elements.get(id);
    },
  };
  globalThis.addEventListener = () => {};
  t.after(() => {
    delete globalThis.window;
    delete globalThis.isTauri;
    delete globalThis.document;
    delete globalThis.addEventListener;
  });
  t.mock.getter(navigator, 'platform', () => 'Win32');
  t.mock.timers.enable({apis:['setTimeout', 'setInterval']});
  const calls = [];
  let latest = {version:'1.2.3', notes:'Updated storage map'};
  mockIPC(command => { calls.push(command); return latest; });
  installUpdates(() => false, () => {});
  const banner = elements.get('update-banner'), install = elements.get('install-update');
  const message = elements.get('update-message'), notes = elements.get('update-notes');

  t.mock.timers.tick(5000);
  await new Promise(setImmediate);
  assert.equal(banner.hidden, false);
  assert.equal(install.hidden, false);
  assert.match(message.textContent, /1\.2\.3 is available/);
  assert.equal(notes.textContent, latest.notes);

  latest = null;
  t.mock.timers.tick(6 * 60 * 60 * 1000);
  await new Promise(setImmediate);
  assert.deepEqual(calls, ['check_for_update', 'check_for_update']);
  assert.equal(banner.hidden, true);
  assert.equal(install.hidden, true);
  assert.equal(message.textContent, '');
  assert.equal(notes.textContent, '');
});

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
