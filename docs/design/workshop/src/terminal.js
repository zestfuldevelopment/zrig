// Dependency-free terminal player. All agent, command and file activity is simulated.
const input=process.stdin,out=process.stdout,readline=require('node:readline');
const launchArgs=process.argv.slice(2),verb=launchArgs.filter(x=>!x.startsWith('-')).slice(0,2).join(' ');
if(launchArgs[0]==='commands'&&launchArgs[1]==='--json'){
 const p=session();p.key('restart');console.log(JSON.stringify({schema:'zrig.commands/1',simulation:true,commands:rigCatalog(p.state)}));return
}
if(launchArgs[0]==='run'&&!launchArgs.includes('--help')){
 // Same deterministic task controller, no renderer, shell or provider.
 const stream=launchArgs.includes('--jsonl'),params=launchArgs.slice(1).filter(a=>!['--json','--jsonl'].includes(a));
 if(params.length!==2||params[0]!=='--scenario'||!/^\d+$/.test(params[1])||Number(params[1])<1||Number(params[1])>28||stream&&launchArgs.includes('--json')){
  console.error(JSON.stringify({simulation:true,error:'Expected run --scenario 1..28 [--json | --jsonl]'}));process.exit(2)
 }
 function emit(result){
  if(stream){
   for(const event of result.events)console.log(JSON.stringify({schema:'zrig.stream/1',simulation:true,type:'event',ref:result.ref,event}));
   console.log(JSON.stringify({schema:'zrig.stream/1',simulation:true,type:'result',ref:result.ref,status:result.status,cents:result.cents,exitCode:rigExit(result.status)}))
  }else console.log(JSON.stringify(result));
  process.exitCode=rigExit(result.status)
 }
 if(+params[1]===28){emit({...pfRead(pfFixture({id:28,pfIdentity:'rig-lead'},2),'full'),calls:[]});return}
 const player=session();player.key('restart');player.key('exCase:'+(Number(params[1])-1));
 const st=player.state,v=current(st),x=v.ex;
 for(let i=0;i<60&&exActive(x);i++)exStep(st,v);
 const result={...pfRead(x.record,'full'),calls:lcState(v).calls};
 emit(result);return
}
if(launchArgs[0]==='evidence'&&!launchArgs.includes('--help')){
 try{
  const [,depth='summary',cursor='0',type,actor]=launchArgs;
  if(input.isTTY||!['status','summary','detail','full','validate'].includes(depth)||!/^\d+$/.test(cursor))throw Error();
  const data=JSON.parse(require('node:fs').readFileSync(0,'utf8'));
  if(data.schema!=='zestful.evidence/1'||data.simulation!==true||!Array.isArray(data.events)||!Array.isArray(data.snapshots)||!Array.isArray(data.artifacts))throw Error();
  const record={...data,files:data.artifacts,points:data.snapshots,expired:data.files===null};
  if(depth==='validate'){
   const ok=pfConsistent(record)&&data.cursor===data.events.length;
   console.log(JSON.stringify({simulation:true,consistent:ok,scope:'Event order and local references only'}));process.exitCode=ok?0:1
  }else{
   console.log(JSON.stringify(pfRead(record,depth,Number(cursor),{...(type&&type!=='*'?{type}:{}),...(actor?{actor}:{})})))
  }
 }catch{console.error('Expected a full workshop evidence JSON export on stdin. See --help.');process.exitCode=2}
 return
}
if(launchArgs.includes('--demo')){console.error('Unknown option. See --help.');process.exit(2)}
if(['doctor','auth status','providers list','models list'].includes(verb)){
 const data={simulation:true,command:verb,network:false,results:verb==='models list'?options.map(m=>m.name):verb==='providers list'?obProviders:verb==='doctor'?['Runtime ready','No live provider checks','Run /doctor for workshop diagnostics']:['Workshop uses fictional accounts only']};
 console.log(launchArgs.includes('--json')?JSON.stringify(data):['zrig workshop',...data.results].join('\n'));process.exit(0)
}
if(launchArgs.includes('--noninteractive')||['auth login','auth logout','providers add'].includes(verb)&&(!input.isTTY||!out.isTTY)){
 console.error(launchArgs.includes('--json')?'{"simulation":true,"error":"interactive_setup_required"}':'Interactive setup required in this workshop.');process.exit(3)
}
if(!input.isTTY||!out.isTTY||process.argv.includes('--help')){
 console.log(`node zrig.cjs [--first | --continue | --offline] [--minimal] [--ascii]
Ctrl+K Q opens appearance before setup or while working. /theme light
--theme auto|dark|light --high-contrast --no-motion --linear --plain
--color auto|truecolor|256|16|mono|plain --no-color --glyphs auto|enhanced|unicode|ascii
/login connects a sample identity. /accounts, /trust, /privacy and /doctor
review setup. Never enter real credentials into the workshop.
/settings opens preferences. /config check validates TOML. /config path
lists the private config.toml, optional project file and policy.toml.
Use --set context.autocompact=ask for a process-only override.
F7 opens models. ! routes, + providers, = local, * one prompt. F6 R usage.
Try /skills, /instructions, /memory or /remember <text>. F6 G reviews context.
Use /plugins or /mcp to inspect offline integrations. Ctrl+K M opens MCP.
Try /mcp issue or /mcp docs. Shift+R tries a tool. F6 X shows usage.
Use /config edit for EDITOR or the built-in editor. Ctrl+X saves.
Full grid at 76 × 24. Ctrl+C cancels input first. /exit reviews active work.
commands --json lists actions. run --scenario 1..28 --json or --jsonl.
Codes 0 accepted, 1 failed, 2 usage, 3 blocked, 4 stopped, 5 partial, 6 unverified.
Press F1 through F10 or Ctrl+K then a number. Ctrl+B switches style.
Enter submits or queues. Ctrl+Enter steers. Ctrl+G also steers.
Up above the first line recalls inputs. Ctrl+Home then Up shows all.
Use /recall to change local input saving (on by default for each agent and repo).
Ctrl+K then A switches between rig-lead and rig-review in the simulation.
Type / at the start of a prompt or press Ctrl+F for inline commands.
In Ctrl+R, Delete removes the selection and Ctrl+Z undoes it for 8 seconds.
Use /clearhistory to clear this agent's inputs for the current repository.
Ctrl+R searches previous inputs. Enter recalls a match. Esc restores your draft.
Shift+Enter or Ctrl+J adds a line. Ctrl+X opens the editor and applies edits.
Ctrl+K then P edits a paste. Ctrl+K then T expands a submitted prompt.
Ctrl+A/E line start/end. Alt+B/F word left/right. Ctrl+W deletes a word.
Ctrl+U kills to start. Ctrl+K K kills to end. Ctrl+Y yanks. Ctrl+Z/Alt+Z undo/redo.
Ctrl+K then E edits the queue. Ctrl+K then H runs a held prompt. /stop reviews cancellation.
Drafts autosave locally. Use a terminal with bracketed paste for literal pastes.
Ctrl+O opens permissions. Space shows the sandbox, G grants and D decisions.
Ctrl+K N simulates a blocked download with an offline retry. Ctrl+K B
simulates a missing dependency. Ctrl+K X explains the last block.
Ctrl+K Z cycles reduced, unavailable and restored demo isolation.
Batch simulation · node zrig.cjs run --scenario 1 --json
Use --recover or /recover to review the latest saved execution.
F10 Execution · Ctrl+K 0 opens it. Ctrl+K J selects an execution scenario.
--profile autonomous --budget 5usd --deadline 2h
Ctrl+K V opens workshop evidence scenarios.
node zrig.cjs evidence status|summary|detail|full|validate [cursor] [type] [actor] < full.json
F9 Evidence · t tasks · e export · ? shortcuts. Ctrl+K 9 also opens it.
F8 Export audit log writes JSON in the zrig-workshop state directory.
Modes resume with --continue. Session grants expire on exit.
 Tab reviews a request. @ finds files. @# finds symbols.
Enter inserts a reference. Space previews. V marks lines. Tab attaches.
Ctrl+K F manages attachments, Ctrl+K I toggles the simulated index,
and Ctrl+K C changes a sample file. Drafts include local snapshots.
Ctrl+N advances the turn. Ctrl+P adds context pressure. Ctrl+L hits a limit.
Ctrl+K then U simulates a low allowance, Y a question, W an edit, D a failed test.
Ctrl+T changes effort. Ctrl+H answers from a phone.`);process.exit(0)
}
const env=process.env,args=process.argv.slice(2);
const fs=require('node:fs'),path=require('node:path');
const stateDir=path.join(env.XDG_STATE_HOME||path.join(require('node:os').homedir(),'.local','state'),'zrig-workshop');
const configDir=env.ZRIG_WORKSHOP_CONFIG_HOME||stateDir;
const configPaths={
 user:path.join(configDir,'config.toml'),
 project:path.resolve('.zrig','config.toml'),
 policy:path.join(configDir,'policy.toml')
};
// Keep recovery from one checkout out of another checkout.
const snapshotPath=k=>path.join(configDir,'valid-'+k+(k==='project'?'-'+require('node:crypto').createHash('sha256').update(configPaths.project).digest('hex').slice(0,20):'')+'.toml');
const readLocal=file=>{try{return fs.readFileSync(file,'utf8')}catch(e){if(e.code==='ENOENT')return '';throw e}};
const graphics=!args.includes('--ascii')&&(args.includes('--graphics')||(!env.TMUX&&!env.STY&&(env.TERM_PROGRAM==='zestful-terminal'||env.TERM==='xterm-kitty')));
const cli=args.flatMap((arg,i)=>arg==='--set'?[args[i+1]||'']:arg.startsWith('--set=')?[arg.slice(6)]:[]);
for(const [i,arg] of args.entries()){
 const [flag,inline]=arg.split('='),v=inline??args[i+1];
 const pair=exFlag(flag,v);if(pair===false){console.error('Invalid '+flag);process.exit(2)}if(pair)cli.push(pair)
}
for(const [i,arg] of args.entries()){
 const [flag,value]=arg.split('='),id=flag.slice(2);
 if(['theme','color','background','motion','glyphs'].includes(id)&&flag.startsWith('--')){
  const val=value??args[i+1]??'';
  if(!apOptions.find(o=>o.id===id).values.some(x=>x.toLowerCase()===val.toLowerCase())){console.error('Invalid '+flag);process.exit(2)}
  cli.push('appearance.'+id+'='+val)
 }
}
if(args.includes('--high-contrast'))cli.push('appearance.contrast=high');
if(args.includes('--linear')||args.includes('--plain'))cli.push('appearance.linear=on');
if(args.includes('--plain'))cli.push('appearance.color=plain','appearance.glyphs=ascii');
else if(args.includes('--no-color'))cli.push('appearance.color=mono');
if(args.includes('--minimal'))cli.push('appearance.style=minimal');
if(args.includes('--no-motion'))cli.push('appearance.animation=off');
if(args.includes('--ascii'))cli.push('appearance.glyphs=ascii');
function writeLocal(file,data,expected){
 fs.mkdirSync(path.dirname(file),{recursive:true,mode:0o700});
 const tmp=file+'.'+process.pid+'.tmp';
 fs.writeFileSync(tmp,data,{mode:0o600,flag:'wx'});
 try{
  if(expected!==undefined&&readLocal(file)!==expected)throw Error('File changed. Reload first.');
  fs.renameSync(tmp,file)
 }finally{fs.rmSync(tmp,{force:true})}
}
const terminalPrefs={
 cli,trusted:false,
 paths:Object.entries(configPaths).flatMap(([k,v])=>[k,...v.match(/.{1,64}/g)]),
 read(k){if(k==='project'&&!this.trusted)return '';return readLocal(configPaths[k])},
 last(k){return readLocal(snapshotPath(k))},
 remember(k,t){
  if(k==='project'&&!this.trusted)return;
  const file=snapshotPath(k);
  if(readLocal(file)!==t)writeLocal(file,t)
 },
 write(text,expected){writeLocal(configPaths.user,text,expected)},
 export(name,t){
  fs.mkdirSync(stateDir,{recursive:true,mode:0o700});
  fs.writeFileSync(path.join(stateDir,name),t,{flag:'wx',mode:0o600})
 }
};
// Run the user's editor only after an explicit /config edit, without a shell.
if(env.EDITOR)terminalPrefs.edit=()=>{
 const parts=env.EDITOR.match(/(?:[^\s"']+|"[^"]*"|'[^']*')+/g)?.map(x=>x.replace(/^['"]|['"]$/g,''))||[];
 if(!parts.length)throw Error('Set EDITOR to a local editor.');
 fs.mkdirSync(configDir,{recursive:true,mode:0o700});
 if(!fs.existsSync(configPaths.user))fs.writeFileSync(configPaths.user,'# Personal zrig preferences\n',{mode:0o600,flag:'wx'});
 mouse(false);stopText();if(!linear)out.write(clearArtwork()+ESC+'?2004l'+ESC+'0m'+ESC+'?25h'+ESC+'?7h'+ESC+'?1049l');
 input.setRawMode(false);input.pause();
 try{
  const result=require('node:child_process').spawnSync(parts[0],[...parts.slice(1),configPaths.user],{stdio:'inherit',shell:false});
  if(result.status!==0)throw Error('Editor failed. Check EDITOR and try again.')
 }finally{
  input.setRawMode(true);input.resume();if(!linear)out.write(ESC+'?1049h'+ESC+'?25l'+ESC+'?7l'+ESC+'?2004h');saved=[];visible=false
 }
};
const knowledge={
 read:name=>readLocal(path.join(stateDir,name)),
 write:(name,data,expected)=>writeLocal(path.join(stateDir,name),data,expected)
};
const player=session({light:/^\d+(;\d+)*;(7|15)$/.test(env.COLORFGBG||''),colors:env.NO_COLOR?'Mono':env.TERM==='dumb'?'Plain':env.TERM?.includes('256color')&&!env.COLORTERM?'256':'Truecolor',knowledge,drafts:true,graphics,prefs:terminalPrefs,skipContinue:args.includes('--first')||args.includes('--configured'),
 auditHint:'Save in the zrig-workshop state directory.',
 writeAudit(name,data){
  fs.mkdirSync(stateDir,{recursive:true,mode:0o700});
  fs.writeFileSync(path.join(stateDir,name),data,{mode:0o600,flag:'wx'})
 },
 getItem(key){
  if(key.startsWith('zrig-life-'))key+='-'+require('node:crypto').createHash('sha256').update(configPaths.project).digest('hex').slice(0,20);
  try{return fs.readFileSync(path.join(stateDir,key+'.json'),'utf8')}
  catch(err){if(err.code==='ENOENT')return null;throw err}
 },
 setItem(key,data){
  if(key.startsWith('zrig-life-'))key+='-'+require('node:crypto').createHash('sha256').update(configPaths.project).digest('hex').slice(0,20);
  fs.mkdirSync(stateDir,{recursive:true,mode:0o700});
  const file=path.join(stateDir,key+'.json'),tmp=file+'.'+process.pid+'.tmp';
  fs.writeFileSync(tmp,data,{mode:0o600,flag:'wx'});
  try{fs.renameSync(tmp,file)}finally{fs.rmSync(tmp,{force:true})}
 }
});

if(args.includes('--first'))player.key('firstRun');
else if(args.includes('--configured')||fs.existsSync(configPaths.project))player.key('configured');
else if(args.includes('--recover'))player.key('lcRecover');
else if(args.includes('--continue'))player.key('continueDemo');
else if(args.includes('--offline'))player.key('obCase:offline');
if(['auth login','auth logout','providers add'].includes(verb)&&player.state.gate==='open')obOpen(player.state,verb==='auth logout'?'logout':'login');
if(player.state.graphics===undefined)player.state.graphics=graphics;
const skies=['__MOUNTAIN__','__SUNRISE__'];let art=skies[0];

const imageId=100000+process.pid;
const apc=(cmd,body='')=>'\x1b_G'+cmd+(body?';'+body:'')+'\x1b\\';
const stars=[__TILES__,__DAWN__];let tiles=stars[0];
let visible=false,starId=0,tick=null,started=false;
function clearStar(){
 clearTimeout(tick);
 if(!starId)return '';
 const old=starId;starId=0;return apc('a=d,d=I,i='+old+',q=2')
}
function launch(left,top){
 if(started)return;
 started=true;
 if(!apStyle(player.state).animate)return;
 const start=performance.now()+1000;let last=-1;
 function frame(){
   if(ended||!visible)return;
   const elapsed=performance.now()-start;
   const phase=Math.floor(elapsed/40);
   if(phase>=tiles.length){if(starId)out.write(clearStar());return}
   if(phase>=0&&last!==phase&&!out.writableNeedDrain){last=phase;
    const id=imageId+1+(phase%2);
    const prev=clearStar();
    const patch=apc('a=T,t=d,f=100,i='+id+',c=20,r=2,C=1,z=2,q=2',tiles[phase]);
    out.write(pos(left+26,top)+prev+patch);starId=id
   }
   tick=setTimeout(frame,Math.max(1,Math.ceil((phase+1)*40-elapsed)))
 }
 tick=setTimeout(frame,1000)
}
let textTimer=null;
function stopText(){
 clearTimeout(textTimer);player.state.starPhase=-1
}
function launchText(){
 if(started)return;
 started=true;
 if(!apStyle(player.state).animate)return;
 const start=performance.now()+1000;
 function frame(){
  if(ended)return;
  const elapsed=performance.now()-start;
  const i=Math.floor(elapsed/40);
  player.state.starPhase=i>=16?-1:i;
  if(i<16)textTimer=setTimeout(frame,Math.max(1,Math.ceil(40*(i+1)-elapsed)));
  refresh()
 }
 textTimer=setTimeout(frame,1000)
}
function clearArtwork(){
 if(!visible)return '';
 visible=false;return clearStar()+apc('a=d,d=I,i='+imageId+',q=2');
}
function paintArt(left,top){
 let buf=pos(left+2,top);
 for(let i=0;i<art.length;i+=4096){
  const more=i+4096<art.length?1:0;
  buf+=apc((i?'':'a=T,t=d,f=100,i='+imageId+',c=72,r=6,C=1,q=2,')+'m='+more,art.slice(i,i+4096));
 }
 visible=true;
 return buf
}


let linear=false,lastText='',lastPaint='',lastAlert=false;
const ansiCache=new Map();
function apAnsi(st,colors,c,h,b){
 if(st.mode==='Plain')return '';
 const key=[st.mode,colors[c],colors[h],b,st.bg,h].join();
 if(ansiCache.has(key))return ansiCache.get(key);
 function tone(i,bg){
  if(bg&&i===0&&st.bg!=='Opaque')return '49';
  const rgb=apRgb(colors[i]),prefix=bg?'48':'38';
  if(st.mode==='256')return prefix+';5;'+(16+rgb.reduce((a,x)=>a*6+Math.round(x/51),0));
  if(st.mode==='16'){
   const max=Math.max(...rgb),min=Math.min(...rgb),light=apLum(colors[i])>.179;
   const index=max-min<35?(light?7:0):rgb.reduce((a,x,i)=>a+(x>=(max+min)/2?1<<i:0),0);
   return (bg?40:30)+(light?60:0)+index
  }
  return prefix+';2;'+rgb.join(';')
 }
 const str=ESC+(b?'1':'22')+(st.mono?';'+(h===fg?'7':'27'):';'+tone(c,false)+';'+tone(h,true))+'m';
 ansiCache.set(key,str);return str
}
function apStream(s,grid,force){
 const text=apText(s,grid);
 if(refresh.auto&&!force&&text.replace(/\b\d+s\b/g,'')===lastText.replace(/\b\d+s\b/g,''))return;
 if(force||text!==lastText||refresh.repeat!==s.apRepeat){
  const prev=lastText.split('\n'),next=text.split('\n');
  const changed=next.filter((x,i)=>prev[i]!==x);
  if(!force&&lastText&&prev.length===next.length&&changed.length<next.length/2&&refresh.repeat===s.apRepeat){
   if(changed.length)out.write(changed.join('\n')+'\n')
  }else out.write('\n'+text+'\n');
  lastText=text;refresh.repeat=s.apRepeat
 }
}
const ESC='\x1b[',pos=(x,y)=>ESC+(y+1)+';'+(x+1)+'H';
let timer,saved=[],ended=false;
function leave(){
 if(ended)return;stopText();ended=true;clearInterval(timer);mouse(false);clipboard.clear();clearTimeout(pendingTimer);
 if(!linear)out.write(ESC+'?2004l'+clearArtwork()+ESC+'0m'+ESC+'?7h'+ESC+'?25h'+ESC+'?1049l');
 input.setRawMode(false);input.pause()
}
function refresh(force=false){
 if(ended)return;
 const w=out.columns,h=out.rows;
 const state=player.state,st=apStyle(state);
 const alert=!!(state.waiting||state.overlay==='approve'||state.overlay==='ask');
 if(alert&&!lastAlert&&apGet(state,'alerts')==='On')out.write('\x07');lastAlert=alert;
 const small=w<W||h<H,next=st.linear||small;
 if(next!==linear||!lastPaint){
  if(next&&lastPaint){mouse(false);out.write(clearArtwork()+ESC+'?2004l'+ESC+'0m'+ESC+'?7h'+ESC+'?25h'+ESC+'?1049l')}
  if(!next)out.write(ESC+'?1049h'+ESC+'?25l'+ESC+'?7l'+ESC+'?2004h');
  linear=next;force=true
 }
 const stamp=JSON.stringify(st);
 if(stamp!==lastPaint){force=true;lastPaint=stamp;art=skies[+st.light];tiles=stars[+st.light]}
 if(force){clipboard.clear();saved=[];if(!linear)out.write(clearArtwork()+ESC+'0m'+ESC+'2J')}
 state.screenRows=linear?24:h;state.screenCols=linear?76:w;
 state.apSmall=small;
 if(linear){
  stopText();const snap=apStatus(state);
  const grid=player.grid();
  if(!refresh.auto||force||refresh.snap!==snap||apGet(state,'updates')!=='Complete')apStream(state,grid,force);
  refresh.snap=snap;return
 }
 const grid=clipboard.grid(),cols=grid[0].length,rows=grid.length;
 const show=grid[0][2][4]==='skyline';
 if(grid[0][2][4]==='asciiSky')launchText();else stopText();
 let buf=show?'':clearArtwork();
 if(saved.length&&(saved.length!==rows||refresh.cols!==cols)){saved=[];buf+=ESC+'0m'+ESC+'2J'}
 refresh.cols=cols;
 const left=Math.floor((w-cols)/2),top=Math.floor((h-rows)/2);
 mouse(true);refresh.left=left;refresh.top=top;
 for(let y=0;y<rows;y++){
  let state='',text='';
  for(let [ch,c,col,b] of grid[y]){
   const k=c+'-'+col+'-'+b;
   if(state!==k){text+=apAnsi(st,player.state.apPaint.colors,c,col,b);state=k}
   text+=ch
  }
  if(saved[y]!==text){buf+=pos(left,top+y)+text;saved[y]=text}
 }
 if(show&&!visible){buf+=paintArt(left,top);launch(left,top)}
 if(buf)out.write(buf+ESC+'0m')
}
const keyboard=new (require('node:stream').PassThrough)();
readline.emitKeypressEvents(keyboard);
let mouseOn=false,partial='',pendingTimer;
function mouse(on){
 if(on===mouseOn)return;
 mouseOn=on;
 out.write(on?ESC+'?1002h'+ESC+'?1006h':ESC+'?1006l'+ESC+'?1002l')
}
const clipboard=copyControls(player,text=>{
 out.write('\x1b]52;c;'+Buffer.from(text,'utf8').toString('base64')+'\x07');
 return 'Copy sent to terminal · OSC 52'
},refresh);
function pointer(code,x,y,release){
 if(!mouseOn)return;
 x-=refresh.left;y-=refresh.top;
 const button=code&3;
 if(code&64){
  if(!clipboard.held&&(player.state.editor?.readonly||player.state.fromCompaction||player.state.overlay==='execution'||player.state.overlay==='proof'||player.state.overlay==='knowledge'||player.state.overlay==='extensions'||player.state.overlay==='settings'||player.state.overlay==='inputSearch'||player.state.overlay==='permission'||player.state.overlay==='files'||player.state.overlay==='output'||player.state.overlay==='usage'&&(player.state.tab===2&&!player.state.sub&&player.state.extraWindows||['events','summary','tools','result'].includes(player.state.sub)))){
   clipboard.key(button===0?'ArrowUp':'ArrowDown');refresh()
  }
  return
 }
 if(button!==0)return;
 if(release){
  if(!clipboard.held)return;
  if(!clipboard.up(x,y)){
   const cell=player.grid()[y]?.[x];
   if(cell?.[4]){clipboard.key(cell[4]);refresh()}
  }
 }else if(code&32)clipboard.move(x,y);
 else{clipboard.down(x,y);refresh()}
}
// Keep SGR pointer reports out of readline, including split packets.
const decoder=new (require('node:string_decoder').StringDecoder)('utf8');
const pasteStart='\x1b[200~',pasteEnd='\x1b[201~';
let pasted=null;
const encodedKeys=new Map([['\x1b[13;2u','newline'],['\x1b[27;2;13~','newline'],
 ['\x1b[13;5u','Ctrl+Enter'],['\x1b[27;5;13~','Ctrl+Enter'],['\x1b[13u','Enter']]);
input.on('data',buf=>{
 clearTimeout(pendingTimer);
 let t=partial+decoder.write(buf);partial='';
 while(t.length){
  if(pasted!==null){
   const end=t.indexOf(pasteEnd);
   if(end<0){
    const n=t.lastIndexOf('\x1b');
    if(n>=0&&pasteEnd.startsWith(t.slice(n))){partial=t.slice(n);t=t.slice(0,n)}
    pasted+=t;return
   }
   const text=pasted+t.slice(0,end);pasted=null;t=t.slice(end+pasteEnd.length);
   const s=player.state;
   if(s.overlay==='inputSearch')clipboard.key('findInput:'+s.inputSearch.query+text);
   else if(s.overlay==='knowledge'||s.overlay==='extensions'||s.overlay==='settings'||s.overlay==='files'&&s.picker.mode==='list'||s.editor||inlineMenu(s)||s.mode==='chat'&&!s.overlay&&!s.confirm)clipboard.key('paste:'+text);
   refresh();continue
  }
  if(t.startsWith(pasteStart)){pasted='';t=t.slice(pasteStart.length);continue}
  const encoded=[...encodedKeys.keys()].find(prefix=>t.startsWith(prefix));
  if(encoded){clipboard.key(encodedKeys.get(encoded));t=t.slice(encoded.length);refresh();continue}
  if(t.length>2&&[pasteStart,...encodedKeys.keys()].some(prefix=>prefix.startsWith(t))){partial=t;return}
  const i=t.indexOf('\x1b');
  if(i<0){keyboard.write(t);return}
  if(i){keyboard.write(t.slice(0,i));t=t.slice(i);continue}
  if(/^\x1b[\x00-\x1a]/.test(t)){clipboard.key('Escape');refresh();t=t.slice(1);continue}
  const m=/^\x1b\[<(\d+);(\d+);(\d+)([mM])/.exec(t);
  if(m){pointer(+m[1],m[2]-1,m[3]-1,m[4]==='m');t=t.slice(m[0].length);continue}
  if(t==='\x1b'||t==='\x1b['||/^\x1b\[<[\d;]*$/.test(t)&&t.length<45){
   partial=t;
   pendingTimer=setTimeout(()=>{if(!partial.startsWith('\x1b[<'))keyboard.write(partial);partial=''},35);return
  }
  const end=t.indexOf('\x1b',1);
  if(end<0){keyboard.write(t);return}
  keyboard.write(t.slice(0,end));t=t.slice(end)
 }
});

input.setRawMode(true);input.resume();
process.on('exit',leave);for(const sig of ['SIGTERM','SIGINT','SIGHUP'])process.on(sig,()=>{leave();process.exit()});
out.on('resize',()=>refresh(true));
keyboard.on('keypress',(str,key={})=>{
 const name=key.name||'';
 if(key.ctrl&&name==='c'){
  const s=player.state,v=current(s);
  if(clipboard.held){clipboard.clear();refresh();return}
  if(s.gate!=='open'){leave();return}
  if(s.ap||s.overlay||s.mode!=='chat'||s.confirm||s.prefix||s.recall)clipboard.key('Escape');
  else if(v.draft){setDraft(v,'');saveDraft(s,v);s.notice='Input cleared'}
  else clipboard.key('exitApp');
  if(s.gate==='exit')leave();else refresh();
  return
 }
 if(player.state.overlay==='inputSearch'&&(name==='delete'||key.ctrl&&name==='z')){
  clipboard.key(name==='delete'?'Delete':'undoInput');refresh();return
 }
 const state=player.state;
 if((state.overlay==='knowledge'&&state.kb.page==='edit'||state.overlay==='settings'&&state.settings.page==='edit')&&key.ctrl&&name==='x'){clipboard.key(state.overlay==='knowledge'?'kbSave':'configSave');refresh();return}
 if(!state.ap&&(state.editor||state.mode==='chat'&&!state.overlay&&!state.confirm)){
  const shortcut=str==='\n'||key.sequence==='\n'?'newline':editShortcut(name,key.ctrl,key.meta,key.shift);
  if(shortcut){clipboard.key(shortcut);refresh();return}
 }
 if(key.ctrl&&name!=='return'&&name!=='enter'&&!['b','t','g','r','l','w','y','n','p','u','e','d','o','h','f'].includes(name)&&name!=='k')return;
 let action={up:'ArrowUp',down:'ArrowDown',left:'ArrowLeft',right:'ArrowRight',escape:'Escape',return:key.ctrl?'Ctrl+Enter':'Enter',enter:key.ctrl?'Ctrl+Enter':'Enter',space:' ',backspace:'Backspace',delete:'Delete'}[name];
 if(key.shift&&player.state.overlay==='output'&&player.state.output==='B'&&['left','right'].includes(name))action=name==='left'?'PanLeft':'PanRight';
 if(/^f(?:[1-9]|10)$/.test(name))action=name.toUpperCase();
 if(key.ctrl&&name==='k')action='prefix';if(key.ctrl&&name==='n')action='finishDemo';
 if(name==='tab')action=player.state.slash&&player.state.overlay==='more'?'literal':'Tab';if(name==='home')action='Home';if(name==='end')action='End';if(name==='pageup')action='PageUp';if(name==='pagedown')action='PageDown';if(key.ctrl&&['b','t','g','r','l','w','y'].includes(name))action={b:'style',t:'effort',g:'steerNow',r:'search',l:'limit',w:'approvalDemo',y:'questionDemo'}[name];

 if(key.ctrl&&name==='p')action='pressureDemo';
 if(key.ctrl&&name==='u')action='shortDemo';
 if(key.ctrl&&name==='e')action='editQueue';
 if(key.ctrl&&name==='f')action='slashDemo';
 if(key.ctrl&&name==='d')action='failDemo';
 if(key.ctrl&&name==='h')action='phoneDemo';
 if(key.ctrl&&name==='o')action='permission';
 if(!action&&str&&[...str].length===1&&str>=' '&&!key.ctrl&&!key.meta)action=str;
 if(action)clipboard.key(action);
 if(player.state.gate==='exit'){leave();return}
 refresh()
});
refresh(true);
let poll=0;
timer=setInterval(()=>{if(++poll%6===0)player.watch();if(!out.writableNeedDrain){player.advance();refresh.auto=true;refresh();refresh.auto=false}},125)
