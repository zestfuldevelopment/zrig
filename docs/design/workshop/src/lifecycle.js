// Standalone simulator. No host, supervisor, or external process control.
const lcCommands={lifecycle:'Lifecycle',recover:'Saved execution',restarttask:'Task restart',stop:'Stop execution',calls:'Inference calls',efficiency:'Task efficiency replay'};
const lcVersion=2;
function lcKey(s,v){return 'zrig-life-v27-'+s.identity+'-'+prefSlug(v)}
function lcState(v){
 return v.life??={id:'run-'+Date.now().toString(36)+'-'+v.id,revision:0,restarts:0,source:'Current session',saved:'No snapshot',calls:[],seen:0}
}
function lcMeter(v,model,role,input,output,cents,origin){
 const l=lcState(v),calls=l.calls;
 const previous=calls.filter(c=>c.model===model&&c.role===role).at(-1);
 // Route plans expose a rounded input estimate only. Never infer a cache hit.
 calls.push({call:++l.seen,turn:origin==='route'?v.turns.length+(role==='Primary'?1:0):l.seen,model,role,origin,input,output,cacheRead:null,cacheWrite:null,freshInput:null,estimatedCents:cents,previous:previous?.call||null});
}
function lcEvent(v,what,result){
 const x=v.ex;if(x?.record)exEvent(x,'Lifecycle',what,result,{actor:'Harness'})
}
function lcPack(s,v){
 const l=lcState(v),{pool,record,notes,...execution}=v.ex;
 const job=v.job?{...v.job,files:[]}:null;
 return {schema:lcVersion,identity:s.identity,root:v.root,title:v.title,ref:v.ref,id:l.id,revision:l.revision+1,restarts:l.restarts,time:Date.now(),calls:l.calls,seen:l.seen,
  permission:v.permission||0,cage:cageStatus(v),task:record.task,execution,record,job,
  work:job?v.work:null,turns:v.turns,cx:v.cx,cost:v.cost,pct:v.pct,queue:v.queue||[],requiresFiles:!!(v.job?.files?.length||v.queueFiles?.some(f=>f?.length)),audit:v.audit||[]}
}
function lcSave(s,v,force=false){
 const x=v.ex;if(!x?.record||!v.cx)return false;
 const l=lcState(v);
 if(l.fault)return false;
 if(x.sim&&!l.enabled&&!force)return false;
 const stamp=[x.phase,x.record.events.length,x.reserve,x.cap,x.pos,v.job?.request,v.queue?.length,v.permission,v.cx.id,l.seen].join('/');
 if(!force&&stamp===l.stamp)return true;
 try{
  const data=lcPack(s,v),raw=JSON.stringify(data);
  if(!s.store?.setItem||!repository(s,v).saving||v.cxPrivate||kbSecret(raw)){
   l.saved='Memory only · privacy or storage';l.stamp=stamp;return false
  }
  const key=lcKey(s,v),prev=s.store.getItem(key);
  if(prev){const old=JSON.parse(prev);if(old.schema>lcVersion||old.id===l.id&&old.revision>l.revision)throw Error('State conflict')}
  s.store.setItem(key,raw);l.saved='Saved · revision '+data.revision;l.revision=data.revision;l.stamp=stamp;l.enabled=true;return true
 }catch{
  l.saved='Write failed · suspended';l.fault=true;
  if(exActive(x))exBlock(v,'Paused','Recovery storage unavailable');return false
 }
}
function lcRead(s,v){
 const raw=s.store?.getItem(lcKey(s,v));if(!raw)throw Error('No saved execution in this workspace');
 const d=JSON.parse(raw);
 if(d.schema===1){d.schema=2;d.calls??=[];d.seen??=d.calls.length;d.migrated=true}
 if(d.schema!==lcVersion)throw Error('Unsupported state version · preserved');
 const r=d.record,x=d.execution;
 if(d.identity!==s.identity||d.root!==v.root||!r?.simulation||!Array.isArray(d.turns)||!d.turns.every(t=>Array.isArray(t)&&t.every(f=>typeof f==='string'))||!d.cx?.tasks?.some(t=>t.id===d.task)||!Array.isArray(d.calls)||!Array.isArray(r.events)||!Array.isArray(x?.steps)||!Array.isArray(x.checks)||!Number.isInteger(r.cents)||r.cents<0||!Number.isInteger(x.reserve)||x.reserve<0||!Number.isInteger(x.cap)||x.cap<0||x.cap&&r.cents+x.reserve>x.cap||d.job&&(!Number.isInteger(d.job.turn)||!d.turns[d.job.turn-1]))throw Error('Invalid state · preserved');
 return d
}
function lcLoad(s,v,d){
 const r=d.record,x=d.execution;
 const max=exPref(v,'cents');if(max)x.cap=Math.min(x.cap||max,max);
 if(x.cap&&r.cents+x.reserve>x.cap)throw Error('Current ceiling below committed funds');
 if(x.sim){
  x.pool=allocationOwner(Math.max(1000,x.cap));x.pool.reserve('prior',r.cents);x.pool.settle('prior',r.cents);
  x.checkId='restored';x.pool.reserve(x.checkId,x.reserve)
 }
 const old=x.phase;
 const deadline=exPref(v,'minutes')*60;
 if(deadline)x.deadline=Math.min(x.deadline||deadline,deadline);
 if(!x.sim&&x.started&&x.deadline&&Date.now()-x.started>=x.deadline*1000){x.started=null;x.phase='Stopped';x.hold=true;x.reason='Deadline reached'}
 x.auto=false;x.record=r;x.notes=r.events.slice();x.profile=prefLocked(v,'execution.profile')?exPref(v,'profile'):x.profile;
 const running=['Running','Verifying','Recovering','Waiting'].includes(old);
 if(running&&x.phase!=='Stopped'){x.prior=old;x.phase='Paused';x.reason='Restored · review before resuming';x.hold=true}
 if(d.requiresFiles&&(running||old==='Paused')){x.phase='Blocked';x.reason='Files require a fresh submission';x.hold=true}
 if(x.sim&&x.steps[x.pos]==='reconcile'){x.phase='Paused';x.prior='Recovering';x.reason='Reconcile PR before any retry';x.hold=true}
 if(x.sim&&x.approved){x.approved=false;if(x.steps[x.pos]==='edit')x.profile='Supervised'}
 if(d.permission===1||v.permission===1)v.permission=1;
 else if(d.permission!==2||v.permission!==2)v.permission=0;
 v.cage=Math.max(cageStatus(v),d.cage||0);
 const life={id:d.id,revision:d.revision,restarts:d.restarts+1,calls:d.calls,seen:d.seen,enabled:true,source:d.migrated?'Migrated v1 to v2':'Restored from disk',saved:'Saved · revision '+d.revision};
 Object.assign(v,{title:d.title,ref:d.ref,turns:d.turns,cx:d.cx,cost:d.cost,pct:d.pct,job:d.job,proofs:{[d.task]:r},ex:x,life,grant:undefined,queue:d.queue,queueFiles:[],held:!!d.queue.length,audit:d.audit,runs:{},delay:0,status:d.job?.state==='running'?'Running':'Saved',cxDemo:true});
 if(d.job){v.work=d.work;v.runs[d.job.turn]=d.job}
 s.waiting=d.job?.request||'';s.pick=-1;
 lcEvent(v,'Restart '+life.restarts,'Restored '+old+' · no inference');
 if(x.steps[x.pos]==='reconcile')lcEvent(v,'Unknown external outcome','Check PR reference first');
 exSync(v);lcSave(s,v,true)
}
function lcOpen(s,k){
 exOpen(s);exSub(s,({restarttask:'Restart',recover:'Recover',calls:'Call meter',efficiency:'Efficiency',stop:'Stop'})[k]||'Lifecycle')
}
function lcRows(s,page,add){
 const v=current(s),x=v.ex,l=lcState(v),r=x.record;
 if(page==='Lifecycle'){
  add('◈ Execution',x.phase,'Timeline');add('Session',l.id);add('State · v'+lcVersion,l.saved);
  add('Recovery',l.source);add('Restarts',l.restarts);add('Model calls',l.calls.length,'Call meter');add('Efficiency replay','20 repairs','Efficiency');
  if(r){add('Save recovery point','Local only','lcSave');add('Restart execution','Preview','Restart')}
  add('Recover saved task','Preview','Recover');
  if(x.phase==='Paused')add('Resume safely','Review','Resume');else if(exActive(x))add('Pause at boundary','Review','Pause');
  add('Stop execution','Review','Stop');add('Lifecycle events','F9','proof')
 }else if(page==='Efficiency'){
  add('Known fixes · estimated units','No provider','',null,sky);
  add('Variant','Pass    Turns    USD / pass');
  for(const [id,b] of Object.entries(lcBench.variants))add(({serial:'Serial',frozen:'Stable prefix',digest:'+ Test digest',batched:'+ Batched tools'})[id],b.accepted+'/20      '+b.medianTurns+'      $'+b.usdPerAccepted.toFixed(5),'Record',b);
  add('Cache model','Ideal prefix reuse');add('Rates','Illustrative only','Record',lcBench.prices)
 }else if(page==='Call meter'){
  add('Calls',l.calls.length);add('Cache reads / writes','Unknown · no provider');
  add('Export metering','JSON','lcExport');
  for(const e of l.calls.slice().reverse())add('#'+e.call+' '+e.role+' · '+e.model,(e.input??'?')+' in  '+(e.output??'?')+' out','Record',e)
 }else if(page==='Recover'||page==='Restart'){
  try{
   const d=page==='Recover'?lcRead(s,v):r?lcPack(s,v):null;
   if(!d){add('No active execution');return}
   add('Task',d.title);add('Last state',d.execution.phase);add('Accounted',pfMoney(d.record.cents)+' + '+pfMoney(d.execution.reserve)+' reserved');
   add('Prior access','Recheck · no temporary grant');add('On restore','Pause active work · no inference');
   if(d.execution.steps[d.execution.pos]==='reconcile')add('External effect','Check PR before retry','',null,amber);
   if(page==='Recover'&&r&&lcState(v).id!==d.id&&exActive(x))add('Open a new session first');
   else add(page+' from snapshot','Enter','lcLoad',{id:d.id,revision:d.revision,restart:page==='Restart'},amber)
  }catch(e){add('Recovery unavailable','', '',null,amber);add(e.message.slice(0,60))}
 }else if(page==='Exit'){
  add('Running task',v.title);add('Save and exit','Preserve for /recover','lcExit');add('Stop and exit','End execution','lcStop');add('Cancel','Esc','lcCancel')
 }
}
function lcAction(s,n,d,key){
 const v=current(s),l=lcState(v),p=s.control;
 try{
  if(n==='lcCancel'){s.overlay='';return}
  if(n==='lcExport'){prefsIO(s).export('zrig-calls-'+Date.now()+'.json',JSON.stringify({simulation:true,calls:l.calls},null,2));p.msg='Call estimates exported';return}
  if(n==='lcSave'){l.fault=false;p.msg=lcSave(s,v,true)?'Recovery point saved':l.saved;return}
  if(n==='lcStop'){if(v.ex.sim)exBlock(v,'Stopped','Stopped by operator');else finishWork(s,v,'Stopped by operator.',true);lcSave(s,v,true);s.gate='exit';return}
  if(n==='lcExit'){if(!lcSave(s,v,true)){p.msg=l.saved;return}s.gate='exit';return}
  if(n==='lcLoad'){
   if(d.restart&&!lcSave(s,v,true)){p.msg=l.saved;return}
   const data=lcRead(s,v);
   if(data.id!==d.id||data.revision!==d.revision)throw Error('Snapshot changed · review again');
   if(l.id!==data.id){if(s.list.some(w=>w.life?.id===data.id))throw Error('Execution already open · use F2');key('newSession')}
   lcLoad(s,current(s),data);lcOpen(s,'lifecycle');s.control.msg='Restored · no model call'
  }
 }catch(e){p.msg=e.message.slice(0,50)}
}
