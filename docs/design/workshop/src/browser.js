function painter(canvas,make,scale=1,inks=palette){
 const g=canvas.getContext('2d'),cw=12*scale,ch=24*scale;
 canvas.width=W*cw;canvas.height=H*ch;
 const cache=new Map();let last=[];
 return (grid,full=false)=>{
 for(let y=0;y<H;y++)for(let x=0;x<W;x++){
 const [char,c,h,b,,span=1]=grid[y][x];if(char==='')continue;const k=span+char+':'+c+':'+h+':'+b;
 if(!full&&last[y*W+x]===k)continue;
 last[y*W+x]=k;
 if(!cache.has(k)){
 const t=make(cw*span,ch);t.width=cw*span;t.height=ch;const p=t.getContext('2d');
 p.fillStyle=inks[h];p.fillRect(0,0,cw*span,ch);
 if(char!==' '){
 const route=routes[0].includes(char)?'spin':routes[1].includes(char)?'icon':routes[2].includes(char)?b?'heavy':'regular':'other';
 if(route==='other'&&typeof window==='undefined')throw Error('Glyph '+char);
 const family={regular:'JBRig',heavy:'JBBoldRig',spin:'ZRSpin',icon:'ZNerd',other:'JBRig'}[route];
 p.font=(route==='icon'?12:20)*scale+'px '+family;p.fillStyle=inks[c];
 p.fillText(char,0,(route==='icon'?16:19)*scale,cw*span)
 }
 cache.set(k,t)
 }
 g.drawImage(cache.get(k),x*cw,y*ch)
 }
 }
}
// A file: page can be opened with browser storage completely disabled.
let volatilePrefs;
try{window.localStorage.getItem('zrig-config-v1-user')}catch{volatilePrefs={}}
const browserPrefs={
 volatile:!!volatilePrefs,
 trusted:false,cli:[],
 paths:volatilePrefs?['Storage disabled · Settings last until this page closes.']:['Browser · localStorage','Personal     zrig-config-v1-user','Project      zrig-config-v1-project','Policy       zrig-config-v1-policy'],
 read(k){if(k==='project'&&!this.trusted)return '';return (volatilePrefs?volatilePrefs[k]:window.localStorage.getItem('zrig-config-v1-'+k))||''},
 last(k){return window.localStorage.getItem('zrig-config-valid-'+k)||''},
 remember(k,t){if((k!=='project'||this.trusted)&&this.last(k)!==t)window.localStorage.setItem('zrig-config-valid-'+k,t)},
 write(t,expected){
  if(this.read('user')!==expected)throw Error('File changed. Reload first.');
  if(volatilePrefs)volatilePrefs.user=t;else window.localStorage.setItem('zrig-config-v1-user',t)
 },
 export(name,data){
  const url=URL.createObjectURL(new Blob([data],{type:name.endsWith('.csv')?'text/csv':name.endsWith('.json')?'application/json':'application/toml'})),a=document.createElement('a');
  a.href=url;a.download=name;
  try{document.body.appendChild(a);a.click()}finally{a.remove();setTimeout(()=>URL.revokeObjectURL(url),30000)}
 }
};
const $=id=>document.getElementById(id),player=session({light:matchMedia('(prefers-color-scheme: light)').matches,reduce:matchMedia('(prefers-reduced-motion: reduce)').matches,knowledge:{
 read:name=>window.localStorage.getItem(name)||'',
 write(name,data,old){if(this.read(name)!==old)throw Error('Memory changed · Reopen and review.');window.localStorage.setItem(name,data)}
},drafts:true,prefs:browserPrefs,graphics:true,
 auditHint:'Download a JSON file to this device.',
 writeAudit(name,data){
  const blob=new Blob([data],{type:'application/json'}),url=URL.createObjectURL(blob);
  const a=document.createElement('a');a.href=url;a.download=name;
  try{document.body.appendChild(a);a.click()}finally{a.remove();setTimeout(()=>URL.revokeObjectURL(url),30000)}
 },
 getItem:key=>window.localStorage.getItem(key),
 setItem:(key,value)=>window.localStorage.setItem(key,value)
}),view=$('view');
let s=player.state,draw,grid;
let paintMap,artwork,tiles;
const skies=['__MOUNTAIN__','__SUNRISE__'].map(data=>{const a=new Image();a.onload=()=>{if(artwork===a&&hasArt())paintSky()};a.src='data:image/png;base64,'+data;return a});
const stars=[__TILES__,__DAWN__].map(set=>set.map(data=>{const t=new Image();t.src='data:image/png;base64,'+data;return t}));
for(const [query,key] of [['(prefers-color-scheme: light)','light'],['(prefers-reduced-motion: reduce)','reduce']]){
 matchMedia(query).addEventListener?.('change',e=>{s.store[key]=e.matches;refresh()})
}
let tick=null,phase=-1;
function stopStar(){clearTimeout(tick);tick=null;phase=-1;s.starPhase=-1}
function hasArt(){return ['skyline','asciiSky'].includes(grid?.[0]?.[2]?.[4])}
function paintSky(){
 if(grid[0][2][4]==='asciiSky'){s.starPhase=phase;grid=player.grid();draw(grid);return}
 if(!artwork.naturalWidth)return;
 const g=view.getContext('2d');g.imageSmoothingEnabled=false;g.drawImage(artwork,48,0,1728,288);
 if(phase>=0&&tiles[phase]?.naturalWidth)g.drawImage(tiles[phase],624,0,480,96)
 if($('phone')?.addEventListener)mhero();
}
function launch(){
 stopStar();
 if(!hasArt()||!apStyle(s).animate)return;
 paintSky();
 const start=performance.now()+1000;let last=-1;
 function frame(){
   if(document.hidden||!hasArt()){stopStar();return}
   const elapsed=performance.now()-start;
   phase=Math.floor(elapsed/40);
   if(phase>=tiles.length){stopStar();paintSky();return}
   paintSky();tick=setTimeout(frame,Math.max(1,Math.ceil((phase+1)*40-elapsed)))
 }
 tick=setTimeout(frame,1000)
}

let launched=false;
function refresh(){
 if(s!==player.state){stopStar();s=player.state;launched=false}
 if(!draw)return;
 const was=grid?.[0]?.[2]?.[4];grid=clipboard.grid();
 const st=apStyle(s);
 if(!st.animate&&tick!==null)stopStar();
 if(paintMap!==s.apPaint){
  paintMap=s.apPaint;artwork=skies[+st.light];tiles=stars[+st.light];
  draw=painter(view,()=>document.createElement('canvas'),2,paintMap.colors)
 }
 document.body.classList.toggle('mist',st.light);
 document.body.classList.toggle('strong',st.high);
 const linear=$('linearView');
 const wasCanvas=document.activeElement===view;
 view.hidden=st.linear;linear.hidden=!st.linear;
 const text=apText(s,grid);
 if(linear.textContent!==text)linear.textContent=text;
 if(st.linear&&wasCanvas)linear.focus();
 if(!st.linear&&document.activeElement===linear)view.focus();
 const status=apStatus(s);
 if(refresh.status!==status||refresh.repeat!==s.apRepeat){
  if(s.ap||s.waiting||s.overlay||s.notice||apGet(s,'updates')!=='Complete'||current(s).status!=='Running')$('announce').replaceChildren(status);
  refresh.status=status;refresh.repeat=s.apRepeat
 }
 draw(grid,was==='skyline'&&grid[0][2][4]!=='skyline');
 if(hasArt()&&!st.linear){paintSky();if(!launched){launch();launched=true}}
 else if(phase!==-1)stopStar();
 $('read').textContent=grid.map(row=>row.map(x=>x[0]).join('').trimEnd()).join('\n');
 mobileRender();
 const repo=repository(s);
 $('saveStatus').textContent=repo.unavailable?'Storage unavailable · Inputs stay in memory':
  (repo.saving?'Saving history in this browser':'History stays in memory')+' · /recall';
 const isOut=s.overlay==='output';
 for(const [id,page] of [['layoutA','A'],['layoutB','B']])$(id).setAttribute('aria-pressed',isOut&&s.output===page);
 $('streamDemo').textContent=s.streaming?'Pause sample':'Stream tests';
 $('streamDemo').disabled=!!(s.stage||s.halts[0]||s.targetStop!==null);
 for(const id of ['layoutA','layoutB','failureDemo'])$(id).disabled=s.targetStop!==null;
 const expanded=isOut&&s.output==='B'&&commandRows(s).length>0;
 const editing=expanded&&s.logFind?.edit;
 const reading=s.overlay==='usage'&&['summary','result'].includes(s.sub);
 $('tools').hidden=!(s.overlay==='usage'&&!s.sub&&s.tab!==2&&toolCalls(current(s),s.tab).length);
 $('copyOutput').hidden=!reading&&(!isOut||!commandRows(s).length||!!editing);
 $('copyOutput').textContent=reading?s.sub==='result'?'Y Copy result':'Y Copy summary':'Y Copy all';
 $('findLog').hidden=!expanded||!!editing;
 $('n').hidden=$('N').hidden=!expanded||!s.logFind||!!editing;
 $('End').hidden=!expanded;
 $('w').hidden=!expanded||!!editing;
 $('w').textContent=s.wrap?'Wrap on':'Wrap off';
 $('w').setAttribute('aria-pressed',s.wrap);
 const pan=expanded&&!s.wrap&&displayRows(s,commandRows(s)[s.agent].lines);
 $('PanLeft').hidden=$('PanRight').hidden=!pan||!pan.limit;
 $('PanLeft').disabled=!pan||!pan.offset;
 $('PanRight').disabled=!pan||pan.offset===pan.limit;
 const pick=s.overlay==='model',scope=pick&&s.page==='scope',chat=s.mode==='chat'&&!s.overlay&&!s.confirm;
 for(const [id,on] of Object.entries({approve:s.overlay==='approve',ask:s.overlay==='ask',show:chat,limit:s.limited>=0,slashDemo:s.overlay==='more'&&s.slash}))$(id).setAttribute('aria-pressed',on);
 for(const [i,id] of ['shortDemo','weeklyDemo'].entries()){
  const w=s.quota[currentProvider(s)]?.[i],on=warnLevel(w?.left);
  $(id).disabled=!w||stopped(s)||s.targetStop!==null;
  $(id).textContent=(i?'Weekly':'5h')+[' → 20%',' → 5%',' reset'][on];
  $(id).setAttribute('aria-pressed',!!on)
 }
 for(const [id,target] of [['workersDemo','workers'],['outputDemo','output'],['commandsDemo','more']])$(id).setAttribute('aria-pressed',s.overlay===target);

 $('style').textContent=s.min?'Minimal':'Pulse';$('limit').textContent=s.limited>=0?'Refill now':'Hit limit';
 const input=$('query'),searching=s.overlay==='inputSearch',list=pick&&s.page==='list',other=['more','rename'].includes(s.overlay),hist=!s.fromCompaction&&!s.overlay&&!s.confirm&&s.mode!=='chat';
 const kb=s.overlay==='knowledge'&&s.kb.page==='list';
 const ext=s.overlay==='extensions'&&['list','tools'].includes(s.extPanel.view.page);
 const setting=s.overlay==='settings'&&s.settings,filtering=setting&&(setting.page==='list'||setting.page==='choose'&&prefNumber(setting.d));
 const reply=s.overlay==='ask',picking=s.overlay==='files'&&['list','limit'].includes(s.picker.mode);
 $('Tab').hidden=!(kb||current(s).kbSuggestion||ext||current(s).ext?.pending||setting&&setting.page==='list'||list||reply||s.overlay==='approve'||(chat&&s.waiting)||s.overlay==='more'&&s.slash||s.overlay==='files'||chat&&home(s));
 $('details').hidden=s.overlay!=='approve';
 input.hidden=s.gate!=='open'||!(kb||ext||filtering||searching||editing||chat||list||other||hist||reply||picking);
 const entry=recalled(s);
 const val=chat&&!s.provider&&s.focus>=0?obState(s).filter:kb?s.kb.q:ext?s.extPanel.view.query:filtering?(setting.page==='list'?setting.query:setting.number):searching?s.inputSearch.query:picking?(s.picker.mode==='limit'?s.picker.number:s.fileTerm):editing?s.logFind.text:reply?s.reply:list?s.filter:chat?(entry?.text??current(s).draft):other?s.overlay==='rename'?s.title:s.term:s.query;
 if(input.value!==val){
  input.value=val;
  if(chat&&document.activeElement===input){
   const cursor=entry?val.length:current(s).cursor;
   input.setSelectionRange(cursor,cursor)
  }
 }
 input.placeholder=chat&&!s.provider&&s.focus>=0?'Filter providers…':kb?'Filter by name or text…':ext?'Find plugins, servers or tools…':filtering?(setting.page==='list'?'Find a setting…':'Enter a number…'):searching?'Search inputs…':picking?(s.picker.mode==='limit'?'Token warning…':'Find a file or #symbol…'):editing?'Search this command…':reply?'Custom reply…':list?'Filter models…':chat?'Edit draft…':other?'Type here…':'Find session…';input.setAttribute('aria-label',input.placeholder);
 for(const [id,on] of Object.entries({switchDemo:s.mode==='quick'&&!s.overlay,usageDemo:s.overlay==='usage'&&s.tab===1,contextDemo:s.overlay==='usage'&&s.tab===0,limitsDemo:s.overlay==='usage'&&s.tab===2,missingDemo:s.missing,moreWindows:s.extraWindows}))$(id).setAttribute('aria-pressed',!!on);
 document.querySelectorAll('[data-key]').forEach(b=>{b.disabled=s.gate!=='open'&&!['restart','firstRun','ascii','style','Escape','F1','trustNow'].includes(b.dataset.key)});
 $('trustNow').hidden=s.gate!=='ask';$('style').textContent=s.min?'Minimal':'Pulse';
 $('steer').hidden=!chat||current(s).status!=='Running'||s.gate!=='open';
 $('finishDemo').hidden=$('steer').hidden||!!s.waiting;
 $('original').hidden=!(s.overlay==='usage'&&['summary','events'].includes(s.sub)&&summaryAt(s)?.source);
 $('slashDemo').disabled=s.gate!=='open'||s.confirm||s.targetStop!==null;
 const tip=$('tip');
 if(s.overlay==='knowledge'){tip.textContent='Enter inspects. Space explains the source. Tab filters. Ctrl+X reviews a file edit.';return}
 if(s.overlay==='extensions'){tip.textContent='Simulation only. Tab filters servers. Shift+R tries a selected tool. Esc returns to your draft.';return}
 if(setting){tip.textContent=({list:'Type to filter. Tab shows overrides. Space explains where the selected value came from.',scope:'Enter saves only the selected scope. Other live sessions keep their own settings.',edit:'Edit personal TOML. Ctrl+X validates and saves. Esc cancels.'})[setting.page]||'Use the highlighted keys. Esc goes back.';return}
 if(s.overlay==='permission'){
  tip.textContent=({mode:'Space shows sandbox limits. G manages grants. D opens the decision history.',details:'P shows the source of each rule. Use Simulate to change sandbox availability.',grants:'Session grants apply to one actor, operation and file. R reviews revocation.',log:'Choose a decision. Enter shows its rule, actor and time. F8 can export the audit log.',need:'The demo can supply a cached dependency or skip testing. Neither changes policy.'})[s.perms.page]||'Follow the panel shortcuts. Esc goes back.';return
 }
 if(chat&&current(s).cage){tip.textContent='Sandbox restrictions are active. Use Simulate → Restore sandbox or Ctrl+K then Z to cycle states.';return}
 if(s.draftIssue&&chat){tip.textContent='Draft storage unavailable. This draft may be lost on reload.';return}
 if(s.editor){tip.textContent=s.editor.readonly?'Scroll to read the entire submitted prompt. Esc returns to the transcript.':'Enter adds a line. Ctrl+X applies your edits. Esc discards changes.';return}
 if(s.overlay==='clearHistory'){tip.textContent='Y clears input history for this agent and repository. Esc cancels.';return}
 if(searching){
  tip.textContent='All words in any order. Delete removes a match from recall. Ctrl+Z undoes it for 8 seconds.';return
 }
 if(s.recall?.prefix){
  tip.textContent=entry?'↑ and ↓ browse this agent’s matches in this repository. → edits a copy. Esc restores your draft.':
   'Keep typing to change the prefix. Home then ↑ browses all inputs.';return
 }
 if(entry){
  tip.textContent='Enter submits the selected input. → edits a copy. Esc restores your draft.';return
 }
 if(s.overlay==='more'&&s.slash){
  const args=slashArgs(s);
  tip.textContent=args&&commandCompletion(s,args.items[s.more],args)!==null?
   '↑ ↓ selects a match. → fills in its name. Esc restores your draft.':
   args?'Esc restores your draft. F8 shows all commands.':
   'Type /mo and press → to see models. Tab inserts literal text. Esc restores your draft.';return
 }
 if(s.overlay==='setup'){tip.textContent='Setup workshop · Simulated identities only. Never enter real credentials.';return}
 if(s.gate!=='open'){tip.textContent=s.gate==='exit'?'Exited. Restart to reopen the local demo.':'Y trusts this sample repository. R restricts access. N exits. F1 explains the choice.';return}
 if(s.overlay==='files'){tip.textContent=({list:'Enter references. Tab attaches and keeps the list open. Space previews. # searches definitions.',preview:'V marks a range. Move to extend it. Tab attaches the selection. Enter inserts its path and lines.',attachments:'Delete removes the selected attachment. Esc returns to the draft.'})[s.picker.mode]||'Choose an action in the panel. Esc goes back.';return}
 if(chat&&s.waiting){tip.textContent='Press Tab to review the request. Your draft stays in the composer.';return}
 if(chat&&home(s)){tip.textContent=!s.provider?'↑ ↓ to select · Enter to continue · Esc to draft · / for setup commands.':s.list.some(v=>v.turns.length)?'@ finds files. Drop a file or paste an image. Drafts and attachments save locally. Use sample data.':'Try a prompt or press Tab to choose an example. Enter submits.';return}
 if(chat&&current(s).job){tip.textContent=s.openRow>=0?'↑ ↓ selects an operation. Enter shows evidence. Esc returns to the composer.':current(s).status==='Running'?multiline(current(s))?'Ctrl+Enter queues. Ctrl+G steers. /stop reviews cancellation.':'↑ recalls inputs. Enter queues. Ctrl+Enter steers. /stop reviews cancellation.':'↑ recalls inputs. ↓ selects an operation. PgUp and PgDn browse earlier turns.';return}
 if(s.fromCompaction){
  $('tip').textContent='← → browses original turns through this compaction. Esc returns to F6. The session stays open.';return
 }
 if(s.overlay==='usage'){
 $('tip').textContent=({backup:'Choose one fallback for this session. Enter reviews the account and billing details.',backupConfirm:'Enter enables the fallback for this simulated session. Esc cancels.',tools:s.tab===1?'Each result counts once. Active results are still in context. Enter shows the original result.':'Only results still in context appear here. ← → filters by tool. Enter opens a result.',result:'Scroll with ↑ ↓ or Page Up / Page Down. Y copies the full result. Esc returns to the list.',events:'↑ ↓ selects a compaction. Enter opens the exact summary. Esc returns to Context.',summary:'F3 shows the original conversation. Y copies the summary. Esc returns to history.',policy:'Choose how this session handles context pressure. Enter applies.',confirm:'Enter compacts this session. Esc cancels.'})[s.sub]||['T opens tool results. Enter opens compaction history. A changes the session policy.','T shows every tool result in this session, including compacted results. Each call counts once.','B configures fallback. F7 switches models. Hit limit simulates an eight-second wait.'][s.tab];
  return
 }
 if(isOut){
  $('tip').textContent=!lab(s)?'Choose Commands to return to the example session.':s.output==='A'?'↑ ↓ selects a command. Enter expands its output. Y copies the full output. Drag to copy a selection.':s.logFind?'Enter jumps to a match. Use n and N to move between hits. Esc clears search.':'Drag to copy a selection. Y copies all output. Shift+←/→ pans with wrap off.';
  return
 }
 const tips={execution:'← → sections · Space steps · A auto · J scenarios · ? shortcuts',proof:'← → sections · t tasks · Enter inspects · e exports · ? shortcuts',quick:'Type to find a session. → previews its history. Enter resumes it.',history:'↑ ↓ selects a session. ← → selects a turn. F8 opens all commands.',more:'Type a name, alias, shortcut or plugin. Esc returns to the previous view.',approve:'Choose an action first. Enter confirms. Esc returns to the draft.',ask:'Pick a number or type a reply, then press Enter. Esc returns to your draft.',output:'Select a step to inspect its output.',usage:'F7 opens model selection. Esc returns to the previous view.',help:'Click a shortcut or press its number.',rename:'Type a new session name. Enter saves it.'};
 if(chat&&lab(s)){
  $('tip').textContent=!current(s).switches?.length?'F8 opens More. Press / at the start of the draft to search the same commands.':current(s).temporary!=null?(s.limited>=0?'Wait for the reset or choose Refill now. The current turn stays on the fallback.':current(s).status==='Running'?'Choose Finish turn, then Enter to try the original model on the next turn.':'Press Enter to send the sample draft on the original model.'):current(s).switches?.length?'F3 shows the model changes on each turn.':'Hit limit simulates an eight-second provider reset. F7 switches models immediately.';
  return
 }
 $('tip').textContent=s.confirm?'Enter confirms the branch. Esc cancels.':tips[s.overlay||s.mode]||(pick&&s.page==='overflow'?'Choose how to handle the extra context. Enter previews the result.':pick&&s.page==='confirming'?'Enter confirms the switch. Esc goes back without changing anything.':scope&&tooLong(s,desired(s))?'Enter continues to the two context options. No changes have been made.':scope?'Enter applies the selected scope. Esc returns to the model list.':pick&&s.page==='effort'?s.direct?'Enter saves the level for the active model.':'Enter stages this level. Review the model and apply it to save.':pick?'Type to filter. Tab adjusts effort.':chat?'Click the effort level or use /effort to adjust the active model.':'Esc returns to the previous view.');
}
function browserCopy(text){
 const fallback=()=>{
  const tmp=document.createElement('textarea');
  tmp.value=text;tmp.readOnly=true;tmp.style.cssText='position:fixed;left:0;top:0;opacity:0';
  document.body.appendChild(tmp);tmp.select();
  let ok=false;
  try{ok=document.execCommand('copy')}catch{}
  tmp.remove();(view.hidden?$('linearView'):view).focus({preventScroll:true});
  if(!ok){
   $('manualText').value=text;$('manual').showModal();$('manualText').select();
   return 'Copy blocked · copy manually'
  }
 };
 if(typeof navigator!=='undefined'&&navigator.clipboard?.writeText){
  try{return navigator.clipboard.writeText(text).catch(fallback)}catch{}
 }
 return fallback()
}
const clipboard=copyControls(player,browserCopy,refresh);
function point(e){
 const r=view.getBoundingClientRect();
 return [Math.floor((e.clientX-r.left)*W/r.width),Math.floor((e.clientY-r.top)*H/r.height)]
}
let skipClick=false;
view.onpointerdown=e=>{
 skipClick=false;
 if(e.button!==0||e.pointerType==='touch')return;
 view.setPointerCapture(e.pointerId);clipboard.down(...point(e));refresh()
};
view.onpointermove=e=>{
 if(clipboard.held)clipboard.move(...point(e));
 view.style.cursor=clipboard.held?'text':hit(e)?'pointer':'text'
};
view.onpointerup=e=>{
 if(!clipboard.held)return;
 skipClick=clipboard.up(...point(e));
 if(view.hasPointerCapture(e.pointerId))view.releasePointerCapture(e.pointerId);
};
view.onpointercancel=view.onlostpointercapture=()=>{if(clipboard.held){clipboard.clear();refresh()}};
function act(k){
 if(['firstRun','restart','configured','manualSetup','replay'].includes(k)){stopStar();launched=false}
 if(k!=='replay')clipboard.key(k);refresh()
}
document.querySelectorAll('[data-key]').forEach(button=>button.onclick=()=>{act(button.dataset.key);(view.hidden?$('linearView'):view).focus({preventScroll:true})});
$('simulate').onchange=e=>{if(e.target.value)act(e.target.value);e.target.value='';(view.hidden?$('linearView'):view).focus({preventScroll:true})};

$('original').onclick=()=>{act('F3');(view.hidden?$('linearView'):view).focus({preventScroll:true})};
for(const id of ['workersDemo','outputDemo','pluginDemo','commandsDemo','fallbackDemo','finishDemo','shortDemo','weeklyDemo','tools','limitsDemo','moreWindows','missingDemo','copyOutput','findLog','n','N','w','PanLeft','PanRight','layoutA','layoutB','failureDemo','streamDemo','End','newTurn','openList','s','nextEvent','emptyDemo','taskDemo','switchDemo','usageDemo','contextDemo','pressureDemo','approve','ask','show','slashDemo','long','limit','reset','Tab','details','style','ArrowUp','ArrowDown','ArrowLeft','ArrowRight','Enter','Escape'])$(id).onclick=()=>{act(id==='Tab'&&s.overlay==='more'?'literal':id);(id==='findLog'?$('query'):view).focus({preventScroll:true})}
const editable=()=>s.gate==='open'&&(s.editor&&!s.editor.readonly||!s.overlay&&s.mode==='chat'&&!s.confirm);
$('query').oninput=e=>{
 if(s.overlay==='setup'){e.target.value='';return}
 if(!s.provider&&!s.overlay&&s.focus>=0){obState(s).filter=e.target.value.slice(0,20);s.focus=0;refresh();return}
 if(s.overlay==='knowledge'){act('kbInput:'+e.target.value);return}
 if(s.overlay==='extensions'){act('extInput:'+e.target.value);return}
 if(s.overlay==='settings'){act('prefInput:'+e.target.value);return}
 if(editable()){
  const v=current(s),text=e.target.value;
  if(s.recall){act('write:'+text);return}
  let start=0,end=v.draft.length,last=text.length;
  while(start<end&&start<last&&text[start]===v.draft[start])start++;
  while(end>start&&last>start&&text[last-1]===v.draft[end-1]){end--;last--}
  act('replace:'+JSON.stringify([start,end,text.slice(start,last)]));return
 }
 act((s.overlay==='inputSearch'?'findInput:':s.overlay==='files'?'fileInput:':s.overlay==='output'&&s.logFind?.edit?'logInput:':s.overlay==='ask'?'reply:':s.overlay==='model'?'search:':['more','rename'].includes(s.overlay)?'filter:':s.mode==='chat'?'write:':'query:')+e.target.value.replace(/[^ -~]/g,''))
};
$('zoom').onclick=()=>$('zoom').setAttribute('aria-pressed',document.body.classList.toggle('zoom'));
function hit(e){
 const r=view.getBoundingClientRect(),x=Math.floor((e.clientX-r.left)*W/r.width),y=Math.floor((e.clientY-r.top)*H/r.height);
 return grid?.[y]?.[x]?.[4]
}
view.onclick=e=>{if(skipClick){skipClick=false;return}let k=hit(e);if(k)act(k);(k==='findLog'?$('query'):view).focus({preventScroll:true})};
view.addEventListener?.('wheel',e=>{
 if(!(s.editor?.readonly||s.fromCompaction||s.overlay==='knowledge'||s.overlay==='extensions'||s.overlay==='settings'||s.overlay==='permission'||s.overlay==='files'||s.overlay==='inputSearch'||s.overlay==='more'||s.overlay==='output'||s.overlay==='usage'&&(s.tab===2&&!s.sub&&s.extraWindows||['summary','events','tools','result'].includes(s.sub)))||!e.deltaY)return;
 e.preventDefault();act(e.deltaY<0?'ArrowUp':'ArrowDown')
},{passive:false});

// Local workshop only. Capture a snapshot without uploading the source.
function canDrop(){
 return s.gate==='open'&&s.provider&&!s.confirm&&!s.prefix&&!s.recall&&s.mode==='chat'&&(!s.overlay||s.overlay==='files'&&['list','attachments'].includes(s.picker.mode))
}
async function receiveFiles(list,mobile=false){
 if(!canDrop()||!list.length)return;
 const state=s,owner=current(s),entries=[];
 try{
  for(const file of list){
   const path=flatText(file.name||'clipboard.png').replace(/[\\/]/g,'_');
   const kind=/^image\/(png|jpe?g|gif|webp)$/i.test(file.type)?'image':file.type==='application/pdf'?'pdf':file.type?.startsWith('text/')?'text':fileKind(path);
   const body=kind==='text'?await file.text():kind==='binary'?'':await new Promise((resolve,reject)=>{
    const reader=new FileReader();
    reader.onload=()=>resolve(reader.result);reader.onerror=reader.onabort=()=>reject(reader.error);
    reader.readAsDataURL(file)
   });
   entries.push({path,kind,body,bytes:file.size,origin:'drop',version:file.lastModified||1,root:owner.root})
  }
  if(state!==s||owner!==current(s)||!canDrop())return;
  if(mobile){if(mob.offline||mob.owner!==owner)return;mkeys('importFiles:'+JSON.stringify(entries));refresh();return}
  act('importFiles:'+JSON.stringify(entries));(view.hidden?$('linearView'):view).focus({preventScroll:true})
 }catch{
  if(state===s&&owner===current(s)){s.notice='Could not read the dropped file';refresh()}
 }
}
document.addEventListener('dragover',e=>e.preventDefault());
document.addEventListener('drop',e=>{
 e.preventDefault();return receiveFiles(Array.from(e.dataTransfer?.files||[]))
});
// Always treat clipboard input as one literal edit, even if it starts with /.
document.addEventListener('paste',e=>{
 if(e.target.closest?.('#phone'))return;
 if(s.overlay==='setup'||!s.provider&&s.focus>=0){e.preventDefault();return}
 if(![view,$('query'),$('linearView')].includes(e.target)||s.gate!=='open'||s.confirm||s.prefix)return;
 const pictures=Array.from(e.clipboardData?.files||[]).filter(f=>f.type.startsWith('image/'));
 if(pictures.length&&canDrop()){e.preventDefault();return receiveFiles(pictures)}
 const text=e.clipboardData?.getData('text/plain')||'';
 if(!text)return;
 e.preventDefault();
 if(['knowledge','settings','extensions'].includes(s.overlay)){act('paste:'+text);return}
 if(s.overlay==='files'&&s.picker.mode==='list'){act('fileInput:'+s.fileTerm+text);return}
 if(s.overlay==='inputSearch'){act('findInput:'+s.inputSearch.query+text);return}
 if(!editable()&&!inlineMenu(s))return;
 if(e.target===$('query')&&editable()&&!s.recall&&Number.isInteger(e.target.selectionStart)){
  const el=e.target;
  act('replace:'+JSON.stringify([el.selectionStart,el.selectionEnd,text]))
 }else act('paste:'+text);
 (view.hidden?$('linearView'):view).focus({preventScroll:true})
});
document.addEventListener('keydown',e=>{
 if(e.target.closest?.('#phone'))return;
 if($('manual').open||e.target.tagName==='SELECT')return;
 if(s.ap&&e.target.tagName!=='BUTTON'&&['ArrowLeft','ArrowRight','ArrowUp','ArrowDown','Home','End','PageUp','PageDown','Escape','Enter',' '].includes(e.key)){
  e.preventDefault();if(!e.repeat||e.key!=='Enter')act(e.key);return
 }
 if(e.target===$('linearView')&&e.key==='Tab'&&!s.waiting&&!s.overlay)return;
 if(e.target===$('linearView')&&e.ctrlKey&&e.key==='c')return;
 if(e.target.tagName==='BUTTON'&&[' ','Enter'].includes(e.key))return;
 if(s.overlay==='inputSearch'&&!e.altKey&&!e.shiftKey&&!e.isComposing&&
    (e.key==='Delete'||(e.ctrlKey||e.metaKey)&&e.key==='z')){
  e.preventDefault();if(!e.repeat)act(e.key==='Delete'?'Delete':'undoInput');return
 }
 if(!e.isComposing&&editable()&&e.target.tagName!=='BUTTON'){
  const name=e.key.toLowerCase().replace(/^arrow/,'');
  const action=e.shiftKey&&e.key==='Enter'?'newline':editShortcut(name,e.ctrlKey||e.metaKey&&name==='z',e.altKey,e.shiftKey);
  if(action){
   e.preventDefault();if(e.repeat&&action==='editor')return;
   if(e.target===$('query')&&!s.recall&&Number.isInteger(e.target.selectionStart))current(s).cursor=e.target.selectionStart;
   act(action);(view.hidden?$('linearView'):view).focus({preventScroll:true});return
  }
 }
 if(e.ctrlKey&&!e.altKey&&!e.metaKey&&!e.shiftKey&&e.key==='r'){
  e.preventDefault();
  if(s.gate!=='open'||!s.provider||s.confirm||s.mode!=='chat'||s.overlay&&s.overlay!=='inputSearch')return;
  if(e.target===$('query')&&!s.overlay&&!s.recall&&Number.isInteger(e.target.selectionStart))current(s).cursor=e.target.selectionStart;
  (view.hidden?$('linearView'):view).focus({preventScroll:true});act('search');return
 }
 if(s.overlay==='knowledge'&&e.ctrlKey&&e.key.toLowerCase()==='x'&&s.kb.page==='edit'){e.preventDefault();act('kbSave');return}
 if(s.overlay==='settings'&&e.ctrlKey&&e.key.toLowerCase()==='x'&&s.settings.page==='edit'){e.preventDefault();act('configSave');return}
 if(s.overlay==='extensions'&&e.target===$('query')&&['R','+'].includes(e.key)){e.preventDefault();act(e.key);(view.hidden?$('linearView'):view).focus({preventScroll:true});return}
 if(['knowledge','extensions','settings'].includes(s.overlay)&&e.target===$('query')&&e.key===' '){e.preventDefault();act('Space');(view.hidden?$('linearView'):view).focus({preventScroll:true});return}
 if(e.ctrlKey&&e.key.toLowerCase()==='o'&&!e.altKey&&!e.metaKey&&!e.isComposing){
  e.preventDefault();if(!e.repeat){act('permission');(view.hidden?$('linearView'):view).focus({preventScroll:true})}return
 }
 if(e.ctrlKey&&e.key==='g'){e.preventDefault();act('steerNow');return}
 if(e.repeat&&!s.logFind?.edit&&s.overlay==='output'&&e.key.toLowerCase()==='y'){e.preventDefault();return}
 if(e.key==='Tab'&&!e.shiftKey&&(s.overlay==='knowledge'||s.overlay==='extensions'||s.overlay==='settings'||s.editor||s.overlay==='model'&&['list','effort'].includes(s.page)||s.overlay==='more'&&s.slash||['ask','approve'].includes(s.overlay)||!s.overlay&&(s.waiting||s.mode==='chat')||s.overlay==='files')&&e.target.tagName!=='BUTTON'){
  e.preventDefault();act(s.overlay==='more'?'literal':'Tab');(view.hidden?$('linearView'):view).focus({preventScroll:true});return
 }
 if(s.overlay==='output'&&s.output==='B'&&e.shiftKey&&['ArrowLeft','ArrowRight'].includes(e.key)){
  e.preventDefault();act(e.key==='ArrowLeft'?'PanLeft':'PanRight');return
 }
 if(e.repeat&&!s.logFind?.edit&&s.overlay==='output'&&e.key.toLowerCase()==='w')return;
 if(e.ctrlKey&&e.key==='k'){e.preventDefault();(view.hidden?$('linearView'):view).focus({preventScroll:true});act('prefix');return}
 if(e.altKey||e.metaKey||e.ctrlKey&&e.key!=='Enter'||e.isComposing)return;
 if(['ArrowUp','ArrowDown','Enter'].includes(e.key)&&e.target===$('query')&&!s.recall&&!s.overlay&&s.mode==='chat'&&Number.isInteger(e.target.selectionStart)){
  current(s).cursor=e.target.selectionStart
 }
 if(e.target===$('query')&&e.key==='/'&&e.target.selectionStart===0&&!s.overlay&&s.mode==='chat'){
  e.preventDefault();current(s).cursor=0;act('/');(view.hidden?$('linearView'):view).focus({preventScroll:true});return
 }
 if(e.target===$('query')&&e.key==='@'&&!s.overlay&&s.mode==='chat'){
  if(Number.isInteger(e.target.selectionStart)&&!s.recall){
   if(e.target.selectionStart&& !/\s/.test(e.target.value[e.target.selectionStart-1]))return;
   current(s).cursor=e.target.selectionStart
  }
  e.preventDefault();act('@');(view.hidden?$('linearView'):view).focus({preventScroll:true});return
 }
 if(e.target===$('query')&&s.overlay==='files'&&(['ArrowLeft','ArrowRight',' ','PageUp','PageDown','!','~'].includes(e.key)||e.key==='Backspace'&&!e.target.value)){
  e.preventDefault();act(e.key);(view.hidden?$('linearView'):view).focus({preventScroll:true});return
 }
 if(e.target===$('query')&&!/^F(?:[1-9]|10)$/.test(e.key)&&!['Escape','Enter','ArrowDown','ArrowUp'].includes(e.key)){
  // Leave native cursor movement alone when editing inside the field.
  if(e.key!=='ArrowRight'||!(s.overlay==='inputSearch'||inlineMenu(s)||recalled(s))||e.shiftKey||e.target.selectionStart!==e.target.value.length)return
 }
 if(e.target.tagName==='BUTTON'&&[' ','Enter'].includes(e.key))return;
 const fk=/^F(?:[1-9]|10)$/.test(e.key);
 if(fk||['ArrowUp','ArrowDown','ArrowRight','ArrowLeft','Home','End','PageUp','PageDown','Delete','Backspace','Enter','Escape'].includes(e.key)||[...e.key].length===1&&e.key>=' '){
  e.preventDefault();if(e.repeat&&(fk||e.key==='Enter'||e.key==='ArrowRight'&&inlineMenu(s)))return;act(e.ctrlKey?'Ctrl+Enter':e.key);
  if(e.target===$('query')&&['Escape','Enter'].includes(e.key))(view.hidden?$('linearView'):view).focus({preventScroll:true})
 }
});

window.addEventListener?.('storage',e=>{if(e.key?.startsWith('zrig-config-v1-')){player.watch();refresh()}});
Promise.all(['JBRig','JBBoldRig','ZRSpin','ZNerd'].map(n=>document.fonts.load('20px '+n,n==='ZRSpin'?'⠋':n==='ZNerd'?'':'zrig'))).then(f=>{
 if(f.some(t=>!t.length))throw Error();draw=painter(view,()=>document.createElement('canvas'),2);
 try{if(window.localStorage.getItem('zrig-config-v1-project'))act('configured');else if(!window.localStorage.getItem('zrig-setup-v24-'+s.identity))act('firstRun')}catch{}
 $('load').hidden=true;refresh();(view.hidden?$('linearView'):view).focus({preventScroll:true});setInterval(()=>{if(!document.hidden&&player.needsTick(s=>s.gate==='open'&&(s.exLive||s.pfLive||s.notice||s.inputUndos.length||s.list.some(v=>v.ext&&Object.values(v.ext.connections).some(c=>c.retry)||v.delay||v.playSample||v.job?.state==='running')||s.onboard?.pending||rtBusy(s)||s.resetTicks||current(s).cxPending||current(s).transitionTicks||currentAlert(s)||s.compactTicks>0||s.streaming||!s.min&&(current(s).status==='Running'||runningCount(s)>0)))){player.advance();refresh()}},125)
}).catch(()=>$('load').textContent='Fonts could not load. Open in a browser with scripting enabled.');
