const exLinks={workers:'F4  Subagents',output:'F5  Output',usage:'F6  Usage',model:'F7  Model'};
const exRelated=s=>current(s)?.ex?.sim&&Object.hasOwn(exLinks,s.overlay);
const exTime=t=>t>=60?Math.floor(t/60)+'m '+t%60+'s':t+'s';
function exOpen(s,cmd='execution',arg){
 if(Object.hasOwn(lcCommands,cmd)){lcOpen(s,cmd);return}
 const v=current(s),x=exGet(v);s.mode='chat';s.overlay='execution';s.openRow=-1;
 const tab=({budget:1,watchdog:2,verification:3,interventions:4,escalate:4})[cmd]||0;
 s.control={tab,i:0,msg:'',stack:[]};
 const page={cases:'Scenarios',autonomy:arg?'Change profile':'Profiles',budget:arg?'Change budget':'',pause:'Pause',resume:'Resume',retry:'Retry',escalate:'Escalate',handoff:'Handoff'}[cmd];
 if(page)exSub(s,page,arg)
}
function exSub(s,page,data){
 const p=s.control;p.stack.push({page:p.page,i:p.i,data:p.data,tab:p.tab});
 Object.assign(p,{page,data,i:0,msg:''})
}
function exBack(s){const p=s.control;if(p.stack.length)Object.assign(p,p.stack.pop());else s.overlay=''}
function exPause(v){
 const x=v.ex;if(!exActive(x)||!x.record)return;
 x.prior=x.phase;exBlock(v,'Paused','Paused by operator')
}
function exResume(v){
 const x=v.ex;if(v.life?.fault||x.request||x.phase!=='Paused'||x.reason==='Deadline reached')return;
 x.hold=false;x.reason='';x.phase=x.prior||'Running';exEvent(x,'Execution','Operator resumed',x.phase);exSync(v)
}
function exDecide(s,yes){
 const v=current(s),x=v.ex;if(!x.request)return;
 const q=x.request;
 if(yes&&q==='Increase task allocation'){exSub(s,'Change budget',x.cap+150);return}
 exEvent(x,'Decision',q,yes?'Approved':'Denied',{actor:'Operator'});
 x.request='';x.auto=false;
 if(!yes){
  if(!x.sim&&v.job?.state==='running')finishWork(s,v,'Stopped after intervention.',true);
  exBlock(v,'Partial','Decision declined · no automatic retry')
 }
 else{
  if(q==='Approve workspace edit')x.approved=true;
  if(q==='Restore required test'){x.watch='Check restored';exEvent(x,'Recovery','Original test definition','Restored')}
  if(q==='Review alternate strategy')x.watch='Alternative authorised';
  x.phase='Running';x.reason='';x.hold=false;exSync(v)
 }
 exOpen(s);s.control.msg=yes?'Approved · resume with Space or A':'Declined · partial result preserved'
}
function exBudget(s,amount){
 const v=current(s),x=v.ex,spent=x.record?.cents||0;
 if(prefLocked(v,'execution.cents'))return 'Ceiling locked by '+prefSource(v,'execution.cents');
 if(!amount||amount<spent+x.reserve||amount>999999)return 'Below committed amount or outside supported range';
 if(x.sim&&amount>Math.max(1000,x.cap))return 'Project owner ceiling is $10.00 in this scenario';
 const old=x.cap;x.cap=amount;x.override=amount;
 if(x.record){exEvent(x,'Budget','Operator changed '+pfMoney(old),pfMoney(amount),{actor:'Operator'});x.record.limit=amount}
 if(x.request==='Increase task allocation'&&amount>=spent+x.reserve+(x.sim?36:8)){
  x.request='';x.reason='';x.phase=x.sim?'Running':'Ready';x.hold=false
 }
 exSync(v);return 'Task ceiling · '+pfMoney(amount)
}
function exRows(s){
 const p=s.control,v=current(s),x=exGet(v),r=x.record,used=r?.cents||0,cap=x.cap,free=cap-used-x.reserve;
 const page=exRelated(s)?exLinks[s.overlay]:p.page||exTabs[p.tab],a=[];
 const add=(label,value='',next='',data=null,tone=fg)=>a.push({label:String(label),value:String(value),next,data,tone});
 const tab=(name,i,value,tone)=>add(name,value,'tab',i,tone);
 const log=e=>add(e.type+' · '+e.name,e.result,'Record',e,e.result==='Failed'?amber:fg);
 const checks=x.checks.filter(c=>c[1]==='Passed').length;
 const usage=pfMoney(used)+(cap?' / '+pfMoney(cap):' · no ceiling');
 const state=x.phase,elapsed=x.started?Math.round((Date.now()-x.started)/1000):x.seconds;
 if(['Lifecycle','Efficiency','Restart','Recover','Call meter','Exit'].includes(page))lcRows(s,page,add);
 else if(page==='Scenarios')exNames.forEach((n,i)=>add(String(i+1).padStart(2,'0')+'  '+n,'Open','case',i));
 else if(page==='Overview'){
  if(x.request)tab('! '+x.request,4,'Decision needed',amber);
  else if(x.hold)add('! '+x.reason,'Inspect','Record',{state,reason:x.reason},amber);
  add('◈ Profile',x.profile,'Profiles',null,sky);
  add('◇ Containment',r?.sandbox||cageLevels[cageStatus(v)],'Policy');
  tab('◆ Task budget',1,usage,cap&&used>=cap*.7?amber:mint);
  tab('◎ Watchdog',2,x.watch,x.watch==='Healthy'?mint:amber);
  tab('✓ Verification',3,x.checks.length?checks+' / '+x.checks.length+' passed':r?.check||'No checks yet');
  add('◫ Lifecycle','L  Inspect','Lifecycle');
  tab('↗ Intervention',4,x.request?'Pending':x.owner||'Operator');
  add('◫ Time',exTime(elapsed)+(x.deadline?' / '+exTime(x.deadline):' · no deadline'),'Policy');
  if(x.sim)add('◇ Next operation',x.hold?'Suspended':x.steps[x.pos]||'Finished','Timeline',null,sky);
  add('Policy and source','Inspect','Policy');add('Prepare handoff','Preview','Handoff');add('Workshop scenarios','J','Scenarios')
 }else if(page==='Budgets'||page===exLinks.usage){
  const pct=cap?Math.min(100,Math.floor(used*100/cap)):0;
  add('Task expenditure',usage,'Allocation',null,sky);
  if(cap)add('━'.repeat(Math.floor(pct/5))+'─'.repeat(20-Math.floor(pct/5)),pct+'% used','','',pct>=70?amber:mint);
  add('Reserved for '+(x.sim?'checks':'completion'),pfMoney(x.reserve),'Allocation');
  add('Available for work',cap?pfMoney(Math.max(0,free)):'No task ceiling','Allocation');
  if(x.request==='Increase task allocation')add('Review increase','+$1.50','Change budget',cap+150,amber);
  add('Change task ceiling','Review','Allocation');
  if(x.pool)add('Owner allocation',pfMoney(x.pool.snapshot().ceiling),'Owner');
  add('Tokens',r?.tokens??'Unknown','Timeline');add('Avoided repeat input',x.savings+' tokens','Timeline');
  add('Usage attribution','API-equivalent estimate','Timeline');add('Routing',x.route,'Policy');if(!x.sim)add('Routing budget','Model limits','routing')
 }else if(page==='Owner'){
  const b=x.pool.snapshot();add('Owner',x.owner);add('Scope','Isolated workshop pool');add('Ceiling',pfMoney(b.ceiling));add('Settled',pfMoney(b.spent));add('Reserved',pfMoney(b.reserved));add('Uncommitted',pfMoney(b.available));add('Accounting','API-equivalent estimates')
 }else if(page==='Allocation'){
  add('Committed',pfMoney(used+x.reserve));add('Authority',prefLocked(v,'execution.cents')?'Locked':x.sim?'Operator · $10.00 maximum':'Operator');
  for(const n of [...new Set([cap+150,100,250,500,750,1000])])add('Set total ceiling',pfMoney(n),'Change budget',n);
  add('Custom amount','/budget 3.50')
 }else if(page==='Change budget'){
  add('Current ceiling',cap?pfMoney(cap):'None');add('Proposed ceiling',pfMoney(p.data));add('Spent and reserved',pfMoney(used+x.reserve));
  add('Scope','This task only');add('Apply new ceiling','Enter','applyCap',p.data,amber)
 }else if(page==='Watchdog'){
  add('Status',x.watch,'Timeline',null,x.watch==='Healthy'?mint:amber);
  add('Identical failures',x.failures+' / '+x.attempts,'Timeline');add('Repair cycles',x.repairs+' / '+x.maxRepair,'Timeline');
  add('Avoided input',x.savings+' tokens','Timeline');add('Next escalation',x.owner||'Operator','Escalate');
  x.notes.filter(e=>['Advisor','Retry','Efficiency','Recovery'].includes(e.type)).reverse().forEach(log)
 }else if(page==='Verification'){
  add('Acceptance',r?.check||'Unverified','Timeline',null,['Failed','Stale','Unverified'].includes(r?.check)?amber:mint);
  x.checks.forEach(([name,value])=>add(name,value,'Timeline',null,value==='Passed'?mint:amber));
  add('Required checks','Cannot be waived','Policy');add('Artifact revision',r?.version??'Unknown');
  add('Evidence','F9','proof');x.notes.filter(e=>e.type==='Verification').reverse().forEach(log)
 }else if(page==='Intervention'){
  if(x.request){
   add('Decision',x.request,'',null,amber);add('Reason',x.reason);add('Spent',usage);
   add('If declined','Preserve partial result');
   add('Review evidence','F9','proof');
   add('Approve once',x.request==='Increase task allocation'?'Review +$1.50':'Enter','allow',null,mint);
   add('Decline','End attempt','deny',null,amber)
  }else{
   add('Pending decisions','None');add('Escalation owner',x.owner||'Operator','Policy');
   if(exActive(x))add('Request intervention','Review','Escalate');
   add('Prepare handoff','Preview','Handoff')
  }
  x.notes.filter(e=>['Decision','Intervention'].includes(e.type)).reverse().forEach(log)
 }else if(page==='Profiles')exProfiles.forEach(n=>add(n,n===x.profile?'Current':'Review','Change profile',n));
 else if(page==='Change profile'){
  add('Current profile',x.profile);add('Proposed profile',p.data);add('Authority','Unchanged');add('Task budget',usage);
  add('Apply to this session','Enter','applyProfile',p.data,amber)
 }else if(page==='Policy'){
  add('Profile',x.profile);add('Source',x.sim?'Workshop fixture':prefScopes[prefSource(v,'execution.profile')]);
  add('Sandbox',r?.sandbox||cageLevels[cageStatus(v)]);add('Routing',x.route);add('Budget',usage);
  add('Retry threshold',x.attempts);add('Repair limit',x.maxRepair);add('Export policy','Redacted JSON','export')
 }else if(page==='Timeline'||page===exLinks.output)(r?.events||[]).slice().reverse().forEach(log);
 else if(page===exLinks.workers){
  add('Tester','Read only · $0.40 maximum');add('Reviewer','Read only · $0.40 maximum');
  x.notes.filter(e=>e.actor!=='Main'&&e.actor!=='Operator').reverse().forEach(log)
 }else if(page===exLinks.model){
  add('Effective route',x.route);add('Premium capacity','Protected');add('Metered fallback','No automatic opt-in');
  x.notes.filter(e=>['Routing','Provider','Advisor'].includes(e.type)).reverse().forEach(log)
 }else if(page==='Record'){
  for(const [key,val] of Object.entries(p.data))for(let i=0;i<String(val).length;i+=48)add(i?'':key,String(val).slice(i,i+48))
 }else if(page==='Handoff'){
  add('Outcome',state);add('Verification',r?.check||'Unverified');add('Spent',pfMoney(used));add('Objective',r?.objective||v.title);
  add('Evidence reference');add(r?.ref||'No recorded evidence');if(r)add('Export handoff','JSON','export')
 }else if(page==='Help'){
  ['L  Lifecycle and recovery','← →  Sections     ↑ ↓  Select     Enter  Inspect','Space  Step once       A  Toggle automatic playback','P  Pause / resume      J  Pick a scenario','T  Activity            B  Budgets','I  Intervention        V  Verification','F9  Evidence           Esc  Back'].forEach(t=>add(t))
 }else if(['Pause','Resume','Retry','Escalate','Stop'].includes(page)){
  add('Current state',state);add('Reason',x.reason||'Operator request');
  if(page==='Stop'){
   add('Consequences','End this attempt · hold queued work');
   add('External effects','Remain in place');
  }
  if(page==='Stop'&&!(v.job?.state==='running'||x.sim&&['Running','Paused','Waiting','Blocked','Verifying','Recovering'].includes(x.phase)))add('No active execution');
  else if(x.request&&page!=='Stop')tab('Pending decision',4,'Resolve first',amber);
  else if(page==='Pause'&&!exActive(x)||page==='Resume'&&(x.phase!=='Paused'||x.reason==='Deadline reached')||page==='Retry'&&(!x.sim||x.phase!=='Stopped'||x.seconds>=x.deadline)||page==='Escalate'&&!exActive(x))add('Unavailable in this state','', '',null,amber);
  else add(page+' execution','Confirm','operate',page,amber)
 }
 if(!a.length)add('No events recorded');
 return a
}
function exKey(s,k,key){
 const p=s.control,v=current(s),x=v.ex;
 if(exRelated(s)){
  if(k==='Escape'){s.overlay='';return}
  if(k==='Enter'||k.startsWith('exRow:')){const e=exRows(s)[k==='Enter'?p.link||0:+k.slice(6)];exOpen(s);if(e?.next==='Record')exSub(s,'Record',e.data);else exSub(s,'Timeline');return}
  p.link=Math.max(0,Math.min(exRows(s).length-1,(p.link||0)+(k==='ArrowDown'?1:k==='ArrowUp'?-1:0)));return
 }
 p.msg='';
 function tab(i){Object.assign(p,{tab:i,page:'',stack:[],i:0,data:null})}
 if(k==='l'){lcOpen(s,'lifecycle');return}
 if(k==='Escape'){exBack(s);return}
 if(k==='ArrowLeft'||k==='ArrowRight'||k.startsWith('exTab:')){tab(k.startsWith('exTab:')?+k.slice(6):(p.tab+(k==='ArrowLeft'?4:1))%5);return}
 if(k==='j'||k==='?'){exSub(s,k==='j'?'Scenarios':'Help');return}
 if(k==='t'){exSub(s,'Timeline');return}
 if(k==='b'||k==='i'||k==='v'){tab({b:1,i:4,v:3}[k]);return}
 if(k==='p'){if(x.phase==='Paused')exResume(v);else exPause(v);return}
 if(k==='x'){exSub(s,'Stop');return}
 if(k===' '||k==='a'){
  if(!x.sim){p.msg='J opens the execution workshop scenarios';return}
  if(!exActive(x)){p.msg=x.request?'Press I to review the pending decision':'Execution is '+x.phase;return}
  if(k==='a'){x.auto=!x.auto;s.exLive=true}else{x.auto=false;exStep(s,v)}return
 }
 const rows=exRows(s);
 if(k.startsWith('exRow:')){p.i=+k.slice(6);k='Enter'}
 if(k!=='Enter'){p.i=Math.max(0,Math.min(rows.length-1,p.i+({ArrowUp:-1,ArrowDown:1,PageUp:-7,PageDown:7,Home:-999,End:999}[k]||0)));return}
 const item=rows[p.i];if(!item)return;
 const {next:n,data:d}=item;
 if(n.startsWith('lc'))lcAction(s,n,d,key);
 else if(n==='case')key('exCase:'+d);
 else if(n==='tab')tab(d);
 else if(n==='proof')pfOpen(s);
 else if(n==='routing')rtOpen(s,'routingbudget');
 else if(n==='allow'||n==='deny')exDecide(s,n==='allow');
 else if(n==='applyCap'){const m=exBudget(s,d);tab(1);p.msg=m}
 else if(n==='applyProfile'){
  if(!quickPref(s,'execution.profile',d)){p.msg='Profile locked';return}
  x.profile=d;if(x.record)exEvent(x,'Profile','Operator changed profile',d);exSync(v);tab(0);p.msg='Profile changed · authority unchanged'
 }else if(n==='operate'){
  if(d==='Pause')exPause(v);
  if(d==='Resume')exResume(v);
  if(d==='Escalate'&&exActive(x)&&x.record)exBlock(v,'Blocked','Operator requested escalation','Continue within existing limits?');
  if(d==='Stop'&&!x.sim&&v.job?.state==='running'){finishWork(s,v,'Stopped by operator.',true);v.pending=false;s.overlay='';s.notice='Stopped'}
  if(d==='Stop'&&x.sim&&x.phase!=='Completed'){x.request='';exBlock(v,'Stopped','Stopped by operator');s.overlay='';s.notice='Stopped'}
  if(d==='Retry'&&x.sim&&x.phase==='Stopped'&&x.seconds<x.deadline){x.phase='Running';x.reason='';x.hold=false;exEvent(x,'Retry','Operator requested retry','Resumed');exSync(v)}
  tab(0);p.msg='Execution · '+x.phase
 }else if(n==='export'){
  const data=p.page==='Handoff'?pfRead(x.record):{simulation:true,profile:x.profile,cents:x.cap,deadlineSeconds:x.deadline,attempts:x.attempts,maxRepairs:x.maxRepair,source:prefSource(v,'execution.profile')};
  try{prefsIO(s).export('zrig-execution-'+Date.now()+'.json',JSON.stringify(data,null,2));p.msg='Exported JSON'}catch{p.msg='Export unavailable'}
 }else if(n)exSub(s,n,d)
}
function exDraw(s,{frame,line,put,end,clip,band}){
 const p=s.control,x=exGet(current(s)),linked=exRelated(s),rows=exRows(s),idx=linked?'link':'i';
 const focus=p[idx]=Math.min(p[idx]||0,rows.length-1),first=Math.min(Math.max(0,focus-3),Math.max(0,rows.length-8));
 const hot=x.hold||x.request;
 frame(linked?exLinks[s.overlay]:'F10  Execution'+(p.page?'  /  '+p.page:''),(x.sim?'Sim · ':'')+x.phase+(x.auto?' · Auto':''),hot?amber:mint);
 if(linked||p.page)put(5,6,clip(linked?current(s).title:p.page,48),sky,1);
 else{
  let at=5;exTabs.forEach((name,i)=>{at=put(at,6,' '+name+' ',i===p.tab?base:dim,1,i===p.tab?hot?amber:mint:night,'exTab:'+i)+1})
 }
 put(5,7,clip(x.sim?current(s).title:x.record?.objective||current(s).title,49),fg,1);
 end(7,(rows.length>8?(focus+1)+'/'+rows.length+'  ':'')+exTime(x.seconds),dim);
 rows.slice(first,first+8).forEach((item,i)=>{
  const on=i+first===focus,y=8+i,val=clip(item.value,48);
  line(y,on,'exRow:'+(i+first));put(6,y,clip(item.label,val?63-val.length:64),on?sky:item.tone,on);
  if(val)end(y,val,item.tone===fg?on?sky:dim:item.tone)
 });
 const help=linked?'↑↓ Browse   Enter Inspect':p.page?'↑↓ Select   Enter Confirm   ? Help':x.request?'I Review request   ←→ Tabs   J Scenarios':x.phase==='Completed'?'F9 Evidence   T Timeline   J Scenarios':x.sim?'Space Step   A '+(x.auto?'Manual':'Auto')+(x.phase==='Paused'?'   P Resume':'   P Pause')+'   J Cases   ? Help':'←→ Tabs   Enter Inspect   J Scenarios   ? Help';
 put(5,16,clip(p.msg||help,55),p.msg?amber:sky);end(16,'Esc Back',dim,'Escape')
}
function exBanner(s,v,{put,band,right,clip}){
 const x=v.ex,r=x.record;if(!r)return;
 if(x.cap){band(0,55,21,base);right(0,pfMoney(r.cents)+'/'+pfMoney(x.cap),sky,1,null,'F10')}
 if((x.sim||x.hold)&&!v.draft){
  if(x.sim&&!v.draft){band(18,2,72,base);put(3,18,clip(x.hold?'Execution suspended':x.phase==='Completed'?'Verified · task complete':x.auto?'Automatic playback':'Manual playback · Space in F10 to advance',60),x.hold?amber:mint,1,null,'F10')}
  band(2,51,25,base);right(2,clip(x.phase,22),x.hold?amber:mint,1,null,'F10');
  const id=x.request?'Tab':'F10';
  band(14,2,72,x.hold?wine:navy,id);put(3,14,clip(x.request||x.reason||x.profile+' · '+(x.notes.at(-1)?.name||x.phase),49),x.hold?amber:sky,1,null,id);
  right(14,x.request?'Tab Review':'F10 Execution',mint,1,null,id);
  if(x.sim){band(15,2,72,base);put(3,15,clip(r.check+' · '+x.route,52),dim);right(15,'F9 Evidence',sky,1,null,'F9')}
 }
}
