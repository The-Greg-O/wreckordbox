import assert from 'node:assert/strict';
import { copyFileSync, mkdirSync, writeFileSync, existsSync, readdirSync, realpathSync, statSync } from 'node:fs';
import path from 'node:path';

export async function expanded(c) {
  const { scenario, until, root, library, out, command, database, destination, native, load, loaded, view, filter, rows, readOnly, start, stop } = c;
  const app = () => c.app();
  const tree = '[role="treeitem"]';
  const name = 'Desktop regression playlist';
  const menu = '[role="menuitem"]';
  const deck = '[aria-label="Preview player"]';
  const title = '[data-testid="browser-title"]';
  const state = (expression, window) => app().eval(expression,window);
  async function clickText(selector,text,window='main') { await app().click(selector,{text,window}); }
  async function namedButton(text,window='main') {
    const selector = 'button';
    await state(`(() => { const el=[...document.querySelectorAll(${JSON.stringify(selector)})].find(e=>e.textContent.trim()===${JSON.stringify(text)}); if(!el || el.disabled) throw Error('Missing enabled button: '+${JSON.stringify(text)}); el.click(); return true; })()`,window);
  }
  async function waitText(selector,text,window='main') { await until(()=>state(`[...document.querySelectorAll(${JSON.stringify(selector)})].some(e=>e.textContent.includes(${JSON.stringify(text)}))`,window),text); }
  async function collection() { await clickText(tree,'All Tracks'); await waitText(title,'All Tracks ('); }
  async function context(selector,text,entry) {
    await app().click(selector,{text,event:'contextmenu'});
    await waitText(menu,entry);
    await clickText(menu,entry);
  }
  async function pressField(selector,key) { await state(`(() => { const el=document.querySelector(${JSON.stringify(selector)}); if(!el)throw Error('Missing input'); el.dispatchEvent(new KeyboardEvent('keydown',{key:${JSON.stringify(key)},bubbles:true,cancelable:true}));return true;})()`); }
  async function preferences() {
    await app().request({menu:'settings'});
    await until(async()=>(await app().request({windows:true})).includes('preferences'),'Preferences window');
    await waitText('[role="tab"]','Backups','preferences');
  }
  async function closePreferences() {
    command(native,['--close-window',String(c.pid()),'Preferences'],{timeout:15000});
    await until(async()=>!(await app().request({windows:true})).includes('preferences'),'Preferences closes');
  }
  const energy=level=>`[role="radio"][aria-label="Energy ${level}"]`;
  const statusSays=words=>state(`(() => {const text=document.querySelector('footer')?.textContent.toLowerCase()??'';return ${JSON.stringify(words)}.some(w=>text.includes(w));})()`);
  async function nativeDrop(files,targetSelector,{text,cancel=false,ignored=false}={}) {
    command(native,['--layout',String(c.pid())],{timeout:30000});
    await until(()=>state('innerWidth===1200 && innerHeight===800'),'fixed 1200 × 800 viewport');
    await state(`(() => { window.__desktopDrops=[];window.__desktopDrags=[];window.__desktopDragListener ??= e=>window.__desktopDrags.push({trusted:e.isTrusted,types:[...e.dataTransfer.types]});document.removeEventListener('dragenter',window.__desktopDragListener,true);document.addEventListener('dragenter',window.__desktopDragListener,true); window.__desktopDropListener ??= e=>window.__desktopDrops.push({trusted:e.isTrusted,names:[...e.dataTransfer.files].map(f=>f.name),types:[...e.dataTransfer.types]}); document.removeEventListener('drop',window.__desktopDropListener,true); document.addEventListener('drop',window.__desktopDropListener,true);return true;})()`);
    const at = await state(`(() => {const el=[...document.querySelectorAll(${JSON.stringify(targetSelector)})].find(e=>${text===undefined?'true':`e.textContent.includes(${JSON.stringify(text)})`}); if(!el)throw Error('Missing native drop target'); const r=el.getBoundingClientRect(); return {x:r.x+r.width*.65,y:r.y+Math.min(r.height*.65,300),height:innerHeight};})()`);
    const evidence = JSON.parse(command(native,[String(c.pid()),String(at.x),String(at.y),String(at.height),...files,...(cancel?['--cancel']:[])],{timeout:30000}));
    const drops=await state('window.__desktopDrops');
    const drags=await state('window.__desktopDrags');
    assert.ok(drags.some(e=>e.trusted && e.types.includes('Files')),'A trusted native file drag must enter the test window');
    writeFileSync(path.join(out,`native-drop-${c.resultCount()}.json`),JSON.stringify({files,targetSelector,text,evidence,drags,drops},null,2));
    if(cancel) assert.equal(drops.length,0,'Cancelled drag must not reach a drop handler');
    else if(ignored) {assert.ok(drops.length<=1);if(drops.length)assert.equal(drops[0].trusted,true);}
    else { assert.equal(drops.length,1,'OS must deliver exactly one drop'); assert.equal(drops[0].trusted,true,'OS drop must be trusted'); assert.ok(drops[0].types.includes('Files')); }
  }
  const sources=path.join(root,`Finder Sources ${path.basename(root)}`);
  mkdirSync(sources);
  const single=path.join(sources,'Écho café 你好.wav');
  const multi=[path.join(sources,'Two tracks A.wav'),path.join(sources,'Two tracks B.wav')];
  for(const f of [single,...multi])copyFileSync(path.join(library,'audio/Fixture Track 0.wav'),f);
  // A deterministic 120 BPM click track for the analysis and loop checks.
  const rate=44100, frames=rate*16, wave=Buffer.alloc(44+frames*4);
  const template=command('/bin/cat',[single],{encoding:null});
  template.copy(wave,0,0,44);wave.writeUInt32LE(36+frames*4,4);wave.writeUInt32LE(frames*4,40);
  for(let i=0;i<frames;i++){const phase=(i+rate*.45)%(rate/2);const click=phase<rate*.015?Math.sin(2*Math.PI*2000*phase/rate)*Math.exp(-phase/(rate*.003))*.7:0;const value=Math.round((click+Math.sin(2*Math.PI*220*i/rate)*.02)*25000);wave.writeInt16LE(value,44+i*4);wave.writeInt16LE(value,46+i*4);}
  writeFileSync(single,wave);
  const canonical = p=>realpathSync(p).normalize('NFC');
  const held = p=>database().tracks.some(t=>t.path && existsSync(t.path) && canonical(t.path)===canonical(p));

  await scenario('desktop viewport is fixed across reloads and restarts',async()=> {
    assert.deepEqual(await state('({width:innerWidth,height:innerHeight})'),{width:1200,height:800});
  });
  await scenario('playlist creation rename undo and redo persist in SQLCipher',async()=> {
    await context(tree,'Playlist 0','Create New Playlist');
    // The new row opens for its name.
    const input='[data-testid="shell-tree"] input';
    await until(()=>state(`!!document.querySelector('${input}')`),'new playlist asks for its name');
    await app().fill(input,name); await pressField(input,'Enter');
    await waitText(tree,name);
    await until(()=>database().playlists.some(p=>p.name===name),'name reaches SQLCipher');
    await app().request({menu:'undo'});
    await until(()=>!database().playlists.some(p=>p.name===name),'undo reaches SQLCipher');
    await app().request({menu:'redo'}); await waitText(tree,name);
    assert.ok(database().playlists.some(p=>p.name===name));
  });
  await scenario('Energy edit undo and redo reach the database',async()=> {
    await collection();
    const rating=()=>database().tracks.find(t=>t.title==='Fixture Track 1').rating;
    await state(`(() => {const row=[...document.querySelectorAll('[role="row"]')].find(r=>r.querySelector('[data-col="title"]')?.textContent.trim()==='Fixture Track 1');row.querySelector(${JSON.stringify(energy(4))}).click();return true;})()`);
    await until(()=>rating()===4,'Energy reaches SQLCipher');
    await app().request({menu:'undo'}); await until(()=>rating()===0,'Energy undo reaches SQLCipher');
    await app().request({menu:'redo'}); await until(()=>rating()===4,'Energy redo reaches SQLCipher');
  });
  await scenario('native Finder input permission is available',async()=> {
    const access=JSON.parse(command(native,['--preflight']));
    assert.equal(access.accessibility,true); assert.equal(access.postEvents,true);
  });
  await scenario('Finder drops a Unicode filename into an open playlist with its real path',async()=> {
    await clickText(tree,name); await waitText(title,'(0 Tracks)');
    await nativeDrop([single],'[data-testid="track-scroll"]');
    await waitText(title,'(1 Track)');
    assert.ok(held(single),'Imported path must resolve to the original Unicode file');
    await load('Écho café 你好');
  });
  await scenario('repeated Finder import reuses the track and prompts for playlist duplicates',async()=> {
    const before=database().tracks.length;
    await nativeDrop([single],'[data-testid="track-scroll"]');
    await waitText('[role="alertdialog"]','Duplicate');
    await namedButton('Skip duplicates');
    await waitText(title,'(1 Track)');
    assert.equal(database().tracks.length,before);
  });
  await scenario('Finder delivers multiple files directly to a playlist tree row',async()=> {
    await nativeDrop(multi,tree,{text:name});
    await waitText(title,'(3 Tracks)');
    assert.ok(multi.every(held));
  });
  await scenario('a cancelled native Finder drag changes neither library nor playlist',async()=> {
    const before=database();
    const cancelled=path.join(sources,'Cancelled.wav'); copyFileSync(single,cancelled);
    await nativeDrop([cancelled],'[data-testid="track-scroll"]',{cancel:true});
    assert.deepEqual(database(),before);
  });
  await scenario('dropping Finder audio on the toolbar is ignored without navigating away',async()=> {
    const before=database();
    const rejected=path.join(sources,'Invalid target.wav');copyFileSync(single,rejected);
    await nativeDrop([rejected],'header',{ignored:true});
    assert.equal(await state('location.protocol'),'tauri:');assert.deepEqual(database(),before);
    await waitText(title,'(3 Tracks)');
  });
  await scenario('unsupported files arrive through Finder and are rejected without data loss',async()=> {
    const unsupported=path.join(sources,'Not audio.txt');writeFileSync(unsupported,'desktop fixture');
    const before=database();
    await nativeDrop([unsupported],'[data-testid="track-scroll"]');
    await until(()=>state(`document.querySelector('footer')?.textContent.includes('Nothing') || document.querySelector('footer')?.textContent.toLowerCase().includes('skipped') || document.querySelector('footer')?.textContent.includes('supported') || document.querySelector('footer')?.textContent.includes('No tracks found')`),'unsupported import outcome');
    assert.deepEqual(database(),before);
  });
  await scenario('Finder folder drop creates a playlist and recursively imports its audio',async()=> {
    const folder=path.join(root,`Folder Drop ${path.basename(root)}`);mkdirSync(path.join(folder,'Nested'),{recursive:true});
    const file=path.join(folder,'Nested','Folder tone.wav');copyFileSync(single,file);
    await nativeDrop([folder],'[role="treeitem"][data-kind="collection"]');
    await waitText(tree,path.basename(folder));await clickText(tree,path.basename(folder));await waitText(title,'(1 Track)');
    assert.ok(held(file));
  });
  await scenario('missing audio is refused without replacing the loaded deck',async()=> {
    await collection();await load('Fixture Track 0');
    await app().click('[role="gridcell"][data-col="title"]',{text:'Track 003',event:'dblclick'});
    await until(()=>statusSays(['missing','could not be found']),'missing audio explanation');
    assert.equal(await loaded('Fixture Track 0'),true);
  });
  await scenario('cancelling desktop analysis settings leaves the library unchanged',async()=> {
    await filter('Écho café');
    await until(async()=>await rows()===1,'filter finds the imported track');
    await app().click('[role="gridcell"][data-col="title"]',{text:'Écho café 你好'});
    const before=database();await app().request({menu:'analyze-track'});
    await waitText('dialog','Analysis Setting');await namedButton('Cancel');
    await until(()=>state(`!document.querySelector('dialog[open]')`),'analysis settings closes');
    assert.deepEqual(database(),before);
  });
  await scenario('analysis is launched through the desktop menu and saves readable artifacts',async()=> {
    const before=database().tracks.find(t=>t.title==='Écho café 你好').analysis;
    const oldFile=before?path.join(library,'share',before.replace(/^\//,'')):null;
    const oldTime=oldFile && existsSync(oldFile)?statSync(oldFile).mtimeMs:0;
    // The row is still selected; clicking its title again would edit it.
    await app().request({menu:'analyze-track'});
    await waitText('dialog','Analysis Setting');
    await namedButton('OK');
    await until(()=>Boolean(database().tracks.find(t=>t.title==='Écho café 你好').analysis),'analysis saved',120000);
    const analysed=database().tracks.find(t=>t.title==='Écho café 你好');
    assert.ok(analysed.bpm>=11900 && analysed.bpm<=12100,`Expected 120 BPM fixture, got ${analysed.bpm}`);
    const relative=analysed.analysis;
    const file=path.join(library,'share',relative.replace(/^\//,''));
    await until(()=>existsSync(file) && statSync(file).mtimeMs>oldTime,'analysis artifacts are freshly written',120000);
    assert.ok(existsSync(file)); assert.ok(existsSync(file.replace(/\.DAT$/i,'.EXT')));
  });
  await scenario('beat jumps move the native playhead on the analysed grid',async()=> {
    await load('Écho café 你好');await filter('');
    const elapsed=()=>state(`(() => {const m=/(-?)(\\d+):(\\d+(?:\\.\\d)?)/.exec(document.querySelector('${deck} [data-testid="compact-player-elapsed"]')?.textContent??'');return m?(m[1]?-1:1)*(Number(m[2])*60+Number(m[3])):null;})()`);
    await app().click(`${deck} [role="radio"][aria-label="4 beats"]`);
    const before=await elapsed();assert.notEqual(before,null);
    // Four beats at 120 BPM are two seconds; the readout shows tenths.
    await app().click(`${deck} button[aria-label="Jump forward"]`);
    await until(async()=>Math.abs(await elapsed()-before-2)<=.15,'four beats forward');
    await app().click(`${deck} button[aria-label="Jump back"]`);
    await until(async()=>Math.abs(await elapsed()-before)<=.15,'four beats back');
  });
  const gate='[aria-labelledby="stick-write-title"]';
  async function askExport() {
    await state('(() => {window.__desktopExportStatus=[];window.__desktopExportObserver?.disconnect();window.__desktopExportObserver=new MutationObserver(()=>window.__desktopExportStatus.push(document.querySelector("footer")?.textContent??""));window.__desktopExportObserver.observe(document.querySelector("footer"),{childList:true,subtree:true,characterData:true});return true;})()');
    await context(tree,name,'Export Playlist');await clickText(menu,path.basename(destination));
    await until(()=>state(`!!document.querySelector('${gate}')`),'the export asks first');
  }
  const press=type=>state(`(() => {const el=[...document.querySelectorAll('${gate} button')].find(e=>e.textContent.startsWith('Hold to write'));if(!el)return false;el.dispatchEvent(new PointerEvent('${type}',{bubbles:true,cancelable:true,pointerId:1,button:0,isPrimary:true}));return true;})()`);
  async function hold(ms) { await press('pointerdown');await new Promise(resolve=>setTimeout(resolve,ms));await press('pointerup'); }
  const exported=()=>existsSync(path.join(destination,'PIONEER/rekordbox/export.pdb')) && existsSync(path.join(destination,'PIONEER/rekordbox/exportLibrary.db'));
  await scenario('a protected Stick takes no export until it is unlocked by name and held for',async()=> {
    const stick=path.basename(destination);
    await filter('');await askExport();
    const locked=()=>state(`!!document.querySelector('${gate} [data-stick-protection="protected"]')`);
    assert.equal(await locked(),true);
    await hold(2600);
    assert.equal(await locked(),true,'A hold does nothing on a protected Stick');
    await app().fill(`${gate} input`,'Another Stick');
    await app().click(`${gate} button`,{text:`Unlock ${stick}`});
    await until(()=>state(`!!document.querySelector('${gate} [role="alert"]')?.textContent`),'another name is refused');
    assert.equal(await locked(),true);
    await app().fill(`${gate} input`,stick);
    await app().click(`${gate} button`,{text:`Unlock ${stick}`});
    await until(async()=>!await locked(),'Stick unlocks');
    await hold(500);
    assert.equal(await state(`!!document.querySelector('${gate}')`),true,'Letting go early writes nothing');
    await app().click(`${gate} button`,{text:'Cancel'});
    await until(()=>state(`!document.querySelector('${gate}')`),'export cancelled');
    assert.ok(!existsSync(path.join(destination,'PIONEER')),'Nothing was written to the Stick');
  });
  await scenario('desktop export menu writes both libraries to a temporary destination',async()=> {
    await askExport();await hold(2600);
    await until(exported,'both export databases',60000);
    await until(()=>state(`window.__desktopExportStatus.some(s=>s.includes('Added 1 playlist'))`),'export completes',60000);
    const checked=JSON.parse(command(c.verifier,[destination]));
    assert.equal(checked.verified,true);assert.equal(checked.snapshot.legacy.tracks.length,3);assert.equal(checked.snapshot.one.tracks.length,3);
    writeFileSync(path.join(out,'export-readback.json'),JSON.stringify(checked,null,2));
  });
  await scenario('a second desktop export preserves playable files and playlist membership',async()=> {
    await askExport();await hold(2600);
    await until(()=>state(`window.__desktopExportStatus.some(s=>s.includes('Updated') || s.includes('Already up to date'))`),'second export reports completion',60000);
    const checked=JSON.parse(command(c.verifier,[destination]));
    assert.equal(checked.snapshot.legacy.tracks.length,3);assert.equal(checked.snapshot.one.tracks.length,3);
  });
  await scenario('Preferences creates a real backup ZIP from the disposable library',async()=> {
    await preferences();await clickText('[role="tab"]','Backups','preferences');
    await namedButton('Create backup','preferences');
    await until(()=>state(`document.querySelectorAll('table[aria-label="Library backups"] tbody tr').length===1`,'preferences'),'backup saved',60000);
    const zip=[];function scan(dir){for(const entry of readdirSync(dir,{withFileTypes:true})){const file=path.join(dir,entry.name);if(entry.isDirectory())scan(file);else if(file.endsWith('.zip'))zip.push(file);}}scan(path.join(root,'state'));
    assert.equal(zip.length,1);command('/usr/bin/unzip',['-t',zip[0]]);
    const entries=command('/usr/bin/unzip',['-Z1',zip[0]]).trim().split('\n');
    const master=entries.filter(e=>path.posix.basename(e)==='master.db');assert.equal(master.length,1);
    const readback=path.join(root,'backup-readback');mkdirSync(readback);
    writeFileSync(path.join(readback,'master.db'),command('/usr/bin/unzip',['-p',zip[0],master[0]],{encoding:null}));
    assert.deepEqual(database(readback),database(),'Backup must contain the current tracks playlists metadata and cues');
    await closePreferences();
  });
  await scenario('Library Protection propagates from a real Preferences window',async()=> {
    await collection();await preferences();
    await clickText('[role="tab"]','Advanced','preferences');await clickText('[role="tab"]','Browse','preferences');
    const toggle='label';
    // A backup exists by now, so turning protection off asks nothing more.
    await app().click(toggle,{text:'Protect library edit.',window:'preferences'});
    await until(readOnly,'protection reaches main window');
    await app().click(toggle,{text:'Protect library edit.',window:'preferences'});
    await until(async()=>!await readOnly(),'unlock reaches main window');
    await closePreferences();
  });
  await scenario('imported tracks playlist metadata and analysis survive a process restart',async()=> {
    const before=database();await stop();await start();
    await collection();
    await waitText(tree,name);assert.deepEqual(database(),before);
    await clickText(tree,name);await waitText(title,'(3 Tracks)');
    await load('Écho café 你好');
  });
}
