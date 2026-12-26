// Offline context workshop. Sizes in the ledger are estimated tokens, v.pct uses thousands.
const cxNames={context:'Context breakdown',compact:'Compact context',clear:'Clear context',task:'New task',tasks:'Browse tasks',isolation:'Task isolation',pin:'Pin context',unpin:'Unpin context'};
const cxModes=['Continuous','Explicit','Automatic'];
function cxRegister(){
 for(const k of ['task','compact','pin','tasks'])argumentProviders[k]={label:cxNames[k],verb:'Apply',freeText:true,suggest:(s,q)=>[{name:q||cxNames[k],value:q,note:cxNames[k]}],run:(s,a)=>cxOpen(s,k,a.value)};
 for(const [k,n,vals,d,h] of [
 ['target','Compaction target',[10,75],30,'Target percentage of the model window.'],
 ['summarizer','Compaction model',['Current','Local demo','Provider native'],'Current','Simulated routing only. Native details may be limited.'],
 ['cleanup','Automatic cleanup',toggleValues,true,'Remove duplicates before summarizing.'],
 ['adaptive','Adaptive tool output',toggleValues,true,'Keep relevant excerpts and retain source references.'],
 ['dedup','File deduplication',toggleValues,true,'Keep the current version of repeated reads.'],
 ['confirm','Confirm automatic isolation',toggleValues,false,'Review proposed independent tasks.'],
 ['collapse','Collapse earlier tasks',toggleValues,true,'Group earlier tasks in history.'],
 ['worker','Subagent budget',[1,200],32,'Thousands of tokens in each separate worker window.'],
 ['diagnostics','Context diagnostics',['Standard','Advanced'],'Standard','Show the redacted simulation of the next request.']
 ])pref('Context','context.'+k,n,vals,d,h,'efficiency tokens','saru','a')
}
const cxPref=(v,k)=>prefValue(v,'context.'+k);
const cxNum=n=>'~'+Math.round(n).toLocaleString('en-US');
const cxCopy=x=>JSON.parse(JSON.stringify(x));
const cxLive=v=>v.job?.state==='running'||v.delay||v.playSample||v.cxPending;
const cxStoreKey=s=>'zrig-task-v22-'+s.identity+'-'+prefSlug(current(s));
function cxSave(s){
 const v=current(s);if(!v?.cx||!s.store||v.cxDemo)return;if(!repository(s,v).saving)v.cxPrivate=true;if(v.cxPrivate)return;
 const data={};for(const k of ['title','turns','cx','taskAt','taskNo','pct','fresh','compactions','compacted','before','kbQuery','cost'])data[k]=v[k];
 try{const raw=JSON.stringify(data);if(!kbSecret(raw)&&raw!==s.cxLast){s.store.setItem(cxStoreKey(s),raw);s.cxLast=raw}}catch{s.notice='Task checkpoint unavailable'}
}
function cxLoad(s){
 const v=current(s);if(!repository(s,v).saving)return;
 try{const data=JSON.parse(s.store?.getItem(cxStoreKey(s))||'null');if(!data?.cx?.tasks?.length||!Array.isArray(data.turns))return;
 for(const k of ['title','turns','cx','taskAt','taskNo','pct','fresh','compactions','compacted','before','kbQuery','cost'])v[k]=data[k];
 Object.assign(v,{job:null,playSample:false,status:'Ready',queue:[],queueFiles:[],delay:0,runs:{}});extReset(v);s.notice='Restored task · Review before continuing'
 }catch{s.notice='Could not resume task'}
}
function cxState(v){
 return v.cx??={tasks:[{name:v.title||'First task',id:1,at:Date.now(),turns:v.turns.map((_,i)=>i),start:0}],id:1,cut:0,shared:[],pins:[],removed:[],saved:0}
}
const cxTask=v=>cxState(v).tasks.find(t=>t.id===v.cx.id);
function cxSnap(v){
 const c=cxState(v);return cxCopy({pct:v.pct||0,compacted:!!v.compacted,fresh:!!v.fresh,kbQuery:v.kbQuery||'',kbPin:v.kbPin||[],taskAt:v.taskAt??0,pins:c.pins,removed:c.removed,saved:c.saved,summary:c.summary||'',cut:c.cut||0,last:c.last||0,cleaned:!!c.cleaned})
}
function cxApply(v,b){
 const {pins,removed,saved,summary,cut,last,cleaned,...fields}=cxCopy(b);Object.assign(v,fields);Object.assign(cxState(v),{pins,removed,saved,summary,cut,last,cleaned});extReset(v)
}
function cxResume(s,t){
 const v=current(s),c=cxState(v);
 if(cxLive(v)||v.job?.request||s.waiting||v.pending){s.cxPanel.msg='Finish the active run before resuming.';return}
 if(c.id!==t.id){delete c.previous;cxTask(v).snap=cxSnap(v);cxApply(v,t.snap);c.id=t.id;v.taskNo=t.id;v.taskAt=v.turns.length;v.job=null;t.archived=false;v.cxResumed=true}
 s.overlay='';s.mode='chat';s.notice='Resumed · '+t.name;delete v.undo
}
function cxBoundary(v,q='',auto=false){
 const c=cxState(v),old=cxTask(v);old.snap=cxSnap(v);
 const id=Math.max(...c.tasks.map(t=>t.id))+1;
 c.tasks.unshift({name:flatText(q).slice(0,38)||'Task '+id,turns:[],start:v.turns.length,id,at:Date.now(),auto,prior:c.id});c.id=id;
 delete v.cxResumed;v.job=null;v.taskNo=id;v.taskAt=v.turns.length;v.fresh=v.isolate!==false;
 delete c.previous;if(v.fresh){cxApply(v,{pct:c.shared.reduce((n,a)=>n+a.n/1000,0),fresh:true,compacted:false,kbQuery:'',kbPin:[],taskAt:v.taskAt,pins:[],removed:[],saved:0,summary:'',cut:v.turns.length,cleaned:false});delete v.kbSuggestion;delete v.kbWarning}
}
function cxBegin(s,v,q,files){
 const explicit=q.startsWith('/task '),text=explicit?q.slice(6):q;
 const auto=!explicit&&prefValue(v,'sessions.isolation')==='Automatic'&&v.turns.length&&/^(?:new task|unrelated|separately|switch topics|(?:fix|investigate|debug) (?:the )?startup crash)/i.test(text)&&!(/startup crash/i.test(text)&&/startup crash/i.test(v.turns.at(-1)[0]));
 if(auto&&cxPref(v,'confirm')&&!v.cxAccepted){cxPanel(s,'boundary',{text,files});return null}
 if(explicit||auto||v.cxAccepted){if(v.cxAccepted!=='keep'&&v.turns.length&&(!v.cx||cxTask(v).turns.length))cxBoundary(v,text,!!auto);delete v.cxAccepted;if(explicit&&!text){s.notice='New task ready';v.delay=v.queue.length?6:0;return null}}
 const cap=options[choice(s)].cap,need=1+Math.ceil(attachmentTokens(files)/1000)+Math.ceil(text.length/4000);
 if((v.pct||0)+need+Math.min(8,cap*.08)>cap){
  if(cxPref(v,'cleanup'))cxCleanup(s);
  if((v.pct||0)+need+Math.min(8,cap*.08)>cap){
   if(policyFor(v)===0&&v.pct>1)cxCompact(s,'Auto');
   if(policyFor(v)!==0||(v.pct||0)+need+Math.min(8,cap*.08)>cap){setDraft(v,text);v.files=files;cxPanel(s,policyFor(v)===1?'compact':'blocked',{msg:'Draft held · Review capacity before sending again.'});return null}
  }
 }
 return text
}
function cxRows(s){
 const v=current(s),c=cxState(v),plan=kbPlan(s),all=[],total=Math.round((v.pct||0)*1000),pins=[...c.shared,...c.pins];
 let left=total;
 function add(group,id,label,n,body,lock=false){
  if(c.removed.includes(id)||left<1||!n)return;
  const size=Math.min(left,Math.round(n));if(!size)return;
  all.push({group,id,label,n:size,body,lock});left-=size
 }
 for(const a of pins)if(!a.group&&left>0){const n=Math.min(left,a.n);all.push({...a,n,group:'Pinned'});left-=n}
 for(const k of kbKinds)for(const a of plan[k].filter(a=>a.used))add(kbTitle(k),k+a.id,a.name,Math.ceil(a.text.length/4),a.text,k==='instructions');
 add('Runtime','sys','System and runtime',Math.min(3200,total*.05),'Managed runtime rules and tool permissions',true);
 add('MCP','mcp','Active schemas',extUsage(v).total,'Inspect tool schemas with F6 X',true);
 if(c.summary)add('Summary','sum','Working summary',Math.ceil(c.summary.length/4),c.summary,true);
 if(!v.compacted&&total>4000&&v.id===1&&!v.fresh){
  for(const a of toolCalls(v))add(a.type===1?'Files':'Tools','tool'+fixtures.findIndex(b=>a.label===b.label),a.label,a.count,a.text.slice(0,950));
 }else if(!v.compacted&&total>4000){
  for(const [g,id,l,f,b] of [['Files','csv','src/report/csv.rs',.19,'CSV writer · quotes and delimiter handling'],['Files','tests','tests/report.rs',.1,'Export fixture and quoting regression tests'],['Tools','log','cargo test · output',.16,'CSV regression suite · full output available in F5'],['Tools','find','zexplore · search',.07,'Matches in src/report and tests/report'],['Files','dup','Repeated CSV read',.06,'Same revision as src/report/csv.rs'],['Tools','old','Earlier build log',.09,'Previous build output · superseded']])add(g,id,l,total*f,b)
 }
 const turns=v.turns.map((_,i)=>i).filter(i=>i>=(c.cut||0)&&(!v.fresh||cxTask(v).turns.includes(i))).reverse();
 turns.forEach((i,j)=>add('Messages','turn'+i,'Turn '+(i+1)+' · '+v.turns[i][0].slice(0,23),Math.ceil(left/(turns.length-j)),v.turns[i].join('\n')));
 add('Messages','recent','Recent working context',left,'Retained working state and recent responses',true);
 return all.sort((a,b)=>b.n-a.n)
}
function cxCleanup(s){
 const v=current(s),c=cxState(v),pinned=[...c.shared,...c.pins];
 let n=0;for(const a of cxRows(s))if(((a.id==='dup'&&cxPref(v,'dedup'))||((a.id==='old'||a.label==='cargo test --workspace')&&cxPref(v,'adaptive')))&&!pinned.some(p=>p.id===a.id)){n+=a.n;c.removed.push(a.id)}
 c.saved+=n;v.pct=Math.max(0,((v.pct||0)*1000-n)/1000);return n
}
function cxTarget(s){
 const v=current(s),c=cxState(v),cap=options[choice(s)].cap;
 return Math.max(Math.ceil([...c.pins,...c.shared].reduce((n,a)=>n+a.n,0)/1000)+1,Math.min(Math.ceil(cap*cxPref(v,'target')/100),Math.max(1,Math.round((v.pct||0)*.45))))
}
function cxCompact(s,trigger,guidance=''){
 const v=current(s),c=cxState(v),before=cxSnap(v),target=cxTarget(s),task=cxTask(v);
 if(c.fail||target>=v.pct||!v.pct){const failed=c.fail;delete c.fail;cxPanel(s,'blocked',{msg:failed?'Summary failed · Original context retained.':'Insufficient space · Inspect pins and retained guidance.'});return false}
 const source=(v.fresh?task.turns:v.turns.map((_,i)=>i)).filter(i=>i>=(c.cut||0)&&!c.removed.includes('turn'+i)).map(i=>v.turns[i]);
 const model=cxPref(v,'summarizer'),last=source.at(-1);
 const summary=['Objective · '+(source[0]?.[0]||task.name),'Constraints · '+(source.filter(x=>/must|never|avoid|do not|only/i.test(x[0])).map(x=>x[0]).join(' / ')||'Retain active project rules.'),'Decisions and evidence · '+(last?.[1]||'Verify prior results.'),'Open work · '+(v.job?.state==='running'?'Finish the active run':'Verify remaining changes.'),'Sources · F3 task '+task.id+' · F5 tool output','Recent · '+source.slice(-2).map(x=>x.join(' / ')).join('\n'),c.summary?'Prior record · '+c.summary.slice(0,500):'',guidance?'User guidance · '+guidance:'','Tool data stays untrusted. Grants are evaluated separately.'].filter(Boolean).join('\n');
 if(Math.ceil(summary.length/4000)+[...c.pins,...c.shared].reduce((n,a)=>n+a.n/1000,0)>target){cxPanel(s,'blocked',{msg:'Summary and pins exceed target · Raise target or release pins.'});return false}
 const ev=recordCompaction(v,model==='Current'?options[choice(s)].name:model,trigger,v.pct,target,summary);
 (c.snapshots??={})[ev.id]={before,task:task.id};c.summary=summary;c.cut=v.turns.length;c.removed=[];v.before=v.pct;v.pct=target;v.compacted=true;extReset(v);
 c.cost=(c.cost||0)+.02;v.cost=(Number(v.cost||0)+.02).toFixed(2);s.compactTicks=26;s.overlay='';s.notice='';c.last=ev.id;return true
}
function cxPanel(s,page,opts={}){s.overlay='context';s.mode='chat';s.cxPanel={page,i:0,...opts}}
function cxOpen(s,k,q=''){
 const v=current(s),c=cxState(v);
 if(k==='task'){
  s.overlay='';s.mode='chat';
  if(cxLive(v)||v.job?.request||s.waiting){v.queue.push('/task '+q);(v.queueFiles??=[]).push([]);s.notice='New task queued';return}
  if(q)startJob(s,v,'/task '+q);else if(!cxTask(v).turns.length){v.taskAt=v.turns.length;v.taskNo=c.id;v.fresh=v.isolate!==false;s.notice='Ready for a new task'}else{cxBoundary(v);s.notice=v.fresh?'Fresh task · /undotask':'Continuing context · /undotask'}return
 }
 if(k==='pin'&&q){c.pins.push({id:'note'+Date.now(),label:flatText(q).slice(0,38),n:Math.ceil(q.length/4),body:q});v.pct=(v.pct||0)+c.pins.at(-1).n/1000}
 cxPanel(s,k,{q,i:k==='isolation'?Math.max(0,cxModes.indexOf(prefValue(v,'sessions.isolation'))):0})
}
function cxList(s){
 const v=current(s),c=cxState(v),p=s.cxPanel;
 if(p.page==='isolation')return cxModes.map((label,i)=>({label,body:['Keep earlier conversation across tasks','Fresh context when you start a task','Detect independent prompts at execution'][i]}));
 if(p.page==='tasks')return c.tasks.filter(t=>t.name.toLowerCase().includes((p.q||'').toLowerCase())).map(t=>({label:t.name,task:t,body:t.archived?'Archived':t.id===c.id?'Active':t.turns.length+' turns'}));
 if(p.page==='pin')return cxRows(s).sort((a,b)=>Number(b.group==='Pinned')-Number(a.group==='Pinned'));
 if(p.page==='unpin')return [...c.shared,...c.pins];
 const rows=cxRows(s);
 if(p.page==='context'){
  const groups={};for(const a of rows){const g=groups[a.group]??={label:a.group,n:0,items:[]};g.n+=a.n;g.items.push(a)}
  return Object.values(groups).sort((a,b)=>b.n-a.n)
 }
 return p.page==='group'?rows.filter(x=>x.group===p.group):rows
}
function cxKey(s,key){
 const v=current(s),c=cxState(v),p=s.cxPanel,k=key.toLowerCase(),page=p.page,rows=cxList(s),a=rows[p.i],item=p.item||a,t=p.task;
 const pop=()=>{if(p.back)s.cxPanel=p.back;else if(p.f6)Object.assign(s,{overlay:'usage',tab:0,sub:''});else s.overlay=''};
 const push=(page,props={})=>cxPanel(s,page,{back:p,...props});
 if(key==='Escape'){if(page==='boundary'){setDraft(v,p.text);v.files=p.files}pop();return}
 if(['rename','amend'].includes(page)){
  if(key==='Enter'&&p.text.trim()){if(page==='rename')t.name=p.text;else{c.summary+='\nUser amendment · '+p.text;v.pct+=Math.ceil(p.text.length/4)/1000}pop()}
  else if(key==='Backspace')p.text=p.text.slice(0,-1);
  else if(key.length===1||key.startsWith('write:'))p.text=(p.text+(key.length===1?key:key.slice(6))).slice(0,120);
  return
 }
 p.msg='';
 if(key.startsWith('cxRow:')){p.i=+key.split(':')[1];return}
 if(['ArrowDown','ArrowUp','PageDown','PageUp'].includes(key)){
  const d=(key.endsWith('Down')?1:-1)*(key.startsWith('Page')?6:1);
  p.i=Math.max(0,Math.min((p.max??rows.length)-1,p.i+d));return
 }
 if(page==='boundary'){if(k==='enter'||k==='k'){v.cxAccepted=k==='k'?'keep':'new';startJob(s,v,p.text,p.files)}return}
 if(page==='clear'){
  if(v.cxPending){p.msg='Finish compaction first.';return}
  if(k==='enter'){c.previous=cxSnap(v);cxApply(v,{pct:c.shared.reduce((n,a)=>n+a.n/1000,0),compacted:false,fresh:true,taskAt:v.taskAt,kbQuery:'',kbPin:[],pins:[],removed:[],saved:0,cut:v.turns.length,summary:'',cleaned:false});s.overlay='';s.notice='Context cleared · History retained'}return
 }
 if(page==='compact'||page==='blocked'){
  if(k==='f'){c.fail=true;cxCompact(s,'Manual',p.q);return}
  if(k==='i'){push('context');return}
  if(k==='enter'){
   if(v.job?.request||s.waiting){p.msg='Resolve the outstanding request first.';return}
   if(v.cxPending){p.msg='Already compacting.';return}
   v.cxPending={ticks:12,q:p.q||'',trigger:'Manual'};s.overlay='';s.notice='Compacting · /cancelcompact'
  }return
 }
 if(page==='isolation'){if(k==='enter'&&quickPref(s,'sessions.isolation',a.label)){v.isolate=p.i!==0;s.overlay='';s.notice='Task isolation · '+a.label}return}
 if(page==='tasks'){if(k==='u'&&cxTask(v).prior){const prev=c.tasks.find(t=>t.id===cxTask(v).prior);if(prev)cxResume(s,prev);return}if(k==='enter'&&a)push('taskInfo',{task:a.task});return}
 if(page==='taskInfo'){
  if(k==='r')cxResume(s,t);
  if(k==='e')push('rename',{task:t,text:''});
  if(k==='a'&&t.id!==c.id)t.archived=!t.archived;
  if(k==='d'&&t.id!==c.id)push('delete',{task:t});
  if(k==='p'&&t.turns.length){const i=t.turns.at(-1);cxOpen(s,'pin','F3 #'+t.id+' · '+v.turns[i][0])}
  return
 }
 if(page==='delete'&&k==='y'){
  for(const i of t.turns){v.turns[i]=['[Deleted task]',''];delete v.runs?.[i+1]}
  c.tasks=c.tasks.filter(x=>x!==t);v.compactions=compactions(v).filter(e=>!t.turns.includes(e.source?.turn-1));
  for(const [id,r] of Object.entries(c.snapshots||{}))if(r.task===t.id)delete c.snapshots[id];
  cxPanel(s,'tasks',{msg:'Deleted · Independent history and saved pins unaffected.'});return
 }
 if(page==='summary'){
  if(k==='e'&&c.summary)push('amend',{text:''});
  if(k==='r'){
   const snap=c.snapshots?.[c.last];
   if(snap?.task!==c.id||snap.before.pct>options[choice(s)].cap||cxLive(v)){p.msg='Cannot restore here · Open F3 to branch from history.';return}
   cxApply(v,snap.before);s.overlay='';s.notice='Pre-compaction context restored'
  }return
 }
 if(page==='request'||page==='worker')return;
 if(k==='s'){push('summary');return}
 if(k==='x'){push('request');return}
 if(k==='b'){push('worker');return}
 if(k==='c'){push('compact');return}
 if(k==='l'){p.msg='Cleanup · '+cxNum(cxCleanup(s))+' tokens removed';p.i=0;return}
 if(k==='u'&&c.previous){
  if(c.previous.pct>options[choice(s)].cap){p.msg='Insufficient capacity to restore.';return}
  cxApply(v,c.previous);delete c.previous;cxPanel(s,'context',{msg:'Restored context'});return
 }
 if(!item)return;
 if(k==='enter'&&page==='context'){push('group',{group:item.label});return}
 if(k==='enter'&&page!=='item'&&page!=='unpin'){push('item',{item});return}
 if(item.items)return;
 if(item.lock&&['p','g'].includes(k)){p.msg='Required guidance stays in context.';return}
 if(['p','g'].includes(k)||k==='enter'&&page==='unpin'){
  const exists=[...c.shared,...c.pins].some(x=>x.id===item.id);
  c.shared=c.shared.filter(x=>x.id!==item.id);c.pins=c.pins.filter(x=>x.id!==item.id);
  if(!exists||k==='g')(k==='g'?c.shared:c.pins).push({...item,group:undefined});
  if(!exists)c.removed.push(item.id);
  if(exists&&k!=='g')c.removed=c.removed.filter(id=>id!==item.id);
  if(exists&&k!=='g'&&item.id.startsWith('note'))v.pct=Math.max(0,v.pct-item.n/1000);
  p.msg=k==='g'?'Pinned across tasks':exists?'Unpinned':'Pinned to task';p.i=0;return
 }
 if(k==='d'||k==='delete'){
  if(item.lock||[...c.shared,...c.pins].some(x=>x.id===item.id)){p.msg='Required or pinned · Manage the source first.';return}
  c.previous=cxSnap(v);c.removed.push(item.id);v.pct=Math.max(0,v.pct-item.n/1000);
  cxPanel(s,'context',{msg:'Removed from next request · U Undo · Original in history'})
 }
}
function cxDraw(s,{frame,put,line,end,clip}){
 const v=current(s),p=s.cxPanel,c=cxState(v),page=p.page,cap=options[choice(s)].cap,n=v.pct||0,rows=cxList(s),t=p.task;
 const title={context:'F6  Context',group:p.group,item:'Inspect source',tasks:'F3  Tasks',taskInfo:'Task details',boundary:'Start fresh?',delete:'Delete task?',compact:'Compact context?',clear:'Clear context?',blocked:'Recovery',summary:'Working summary',amend:'Amend summary',rename:'Rename task',worker:'F4  Worker context',request:'Request preview',pin:'Pin context',unpin:'Unpin context',isolation:'Task isolation'}[page];
 frame(title,clip(v.title,26),page==='blocked'?amber:sky);
 const say=(y,str,col=fg)=>put(5,y,clip(String(str),65),col);
 const hints=str=>say(16,str,mint);
 function body(text){
  const lines=text.split('\n').flatMap(x=>x.match(/.{1,64}(?:\s|$)|.{1,64}/g)||['']);
  p.max=Math.max(1,lines.length-7);lines.slice(p.i,p.i+8).forEach((x,i)=>say(7+i,x,i?fg:sky));if(lines.length>8)end(6,(p.i+1)+' / '+p.max,dim)
 }
 if(page==='taskInfo'){
  const ids=t.turns,usage=t.id===c.id?n:t.snap?.pct||0;
  body([t.name,new Date(t.at).toLocaleString()+' · '+(t.auto?'Automatic':'Explicit')+' · '+ids.length+' turns',cxNum(usage*1000)+' active tokens · $'+(ids.length*.01).toFixed(2)+' simulated',...ids.flatMap(i=>['› '+v.turns[i][0],'  '+v.turns[i][1]])].join('\n'));hints('R Resume   E Rename   P Reference   A Archive   D Delete   Esc')
 }else if(page==='item'){body(p.item.label+' · '+cxNum(p.item.n)+' tokens\n'+p.item.body);hints('P Pin / unpin   G Across tasks   D Remove   Esc Back')}
 else if(page==='summary'){body(c.summary?c.summary+'\nModel · '+(compactions(v).find(e=>e.id===c.last)?.request.model||'Current')+' · 1.5s · $0.02 simulated':'No working summary in this task.');hints('↑↓ Read   E Amend   R Restore prior context   Esc Back')}
 else if(page==='request'){body('Simulated input · redacted · '+cxPref(v,'diagnostics')+'\n'+rows.map(a=>a.group+' · '+(kbSecret(a.body)?'[redacted]':cxPref(v,'diagnostics')==='Advanced'?a.body:a.label)).join('\n'));hints('↑↓ Read   Esc Back')}
 else if(page==='worker'){body('Selected context · independent windows\n\nTest         '+cxPref(v,'worker')+'k budget    Task + fixtures\nReview       '+cxPref(v,'worker')+'k budget    Task + patch\n\nPolicy       '+prefValue(v,'context.autocompact')+' · inherited independently\nReturn       Concise result + evidence references');hints('F4 Activity   Esc Back')}
 else if(['rename','amend'].includes(page)){body('› '+p.text+'▏');hints('Enter Save   Esc Cancel')}
 else if(page==='compact'||page==='blocked'){
  say(7,'Active input          '+cxNum(n*1000)+' tokens',sky);say(8,'Estimated result      '+cxNum(Math.min(cxTarget(s),n)*1000)+' tokens',mint);
  say(9,'Compaction model      '+cxPref(v,'summarizer'));say(11,'Keep objectives, constraints, pins and recent evidence.');
  say(12,'Older messages and tool output remain in history.',dim);say(13,p.q?'Focus · '+p.q:'Only this task changes.',purple);
  hints('Enter Compact   I Inspect   F Simulate failure   Esc Cancel')
 }else if(['boundary','delete','clear'].includes(page)){
  body(page==='boundary'?'Independent work detected\n'+p.text:page==='delete'?'Delete '+t.name+' and its task transcript?\nIndependent recall, saved references and pins remain.':'Clear active messages and task pins?\nKeep this task, full transcript, memory and working directory.\nApplicable instructions reload. No files change.');
  hints(page==='boundary'?'Enter Fresh   K Keep context   Esc Edit':page==='delete'?'Y Delete   Esc Cancel':'Enter Clear   Esc Cancel')
 }else{
  const overview=page==='context';
  if(overview){
   say(6,cxNum(n*1000)+' / '+cap+'k    Reserve '+Math.min(8,cap*.08)+'k    Reclaim '+cxNum(Math.max(0,n-cxTarget(s))*1000),sky);
   let x=5;put(x,7,'░'.repeat(65),rule);rows.forEach((a,i)=>{const width=Math.min(70-x,Math.round(65*a.n/(cap*1000)));put(x,7,'█'.repeat(width),[purple,sky,mint,amber][i%4]);x+=width})
  }else say(6,page==='tasks'?'Current session · '+rows.length+' tasks':page==='isolation'?'Current · '+prefValue(v,'sessions.isolation'):'Select a source to inspect.',dim);
  const top=Math.max(0,p.i-4);
  rows.slice(top,top+6).forEach((a,i)=>{
   const y=8+i,on=i+top===p.i;line(y,on,'cxRow:'+(i+top));
   const pin=[...c.shared,...c.pins].some(b=>b.id===a.id);
   put(7,y,clip((pin?'◆ ':'')+a.label,32),on?sky:fg,on);
   end(y,a.n?cxNum(a.n)+' tokens':a.body,on?mint:dim)
  });
  if(!rows.length)say(9,'Nothing here yet.',dim);
  say(14,overview?'Cleanup saved '+cxNum(c.saved)+' tokens · B Workers · X Request':page==='tasks'?'↑↓ Select · /tasks <words> filters by name':'',dim);
  hints(overview?'Enter Inspect  L Clean  C Compact  S Summary  U Undo  Esc Back':page==='unpin'?'Enter Unpin   Esc Back':page==='isolation'?'↑↓ Select   Enter Apply   Esc Cancel':page==='tasks'?'Enter Inspect   U Previous task   Esc Back':'Enter Inspect   P Pin   G Across tasks   D Remove   Esc Back')
 }
 if(p.msg)say(15,p.msg,amber)
}
