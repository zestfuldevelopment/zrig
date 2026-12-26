const exNames=["Healthy execution", "Supervised execution", "Approaching budget", "Budget exhausted", "Additional allocation", "Subscription fallback", "Upcoming reset", "Protected capacity", "Repeated failed tests", "Repeated reads", "Excessive output", "Stuck agent", "Sandbox denial", "Missing authority", "Lead decision", "Human decision", "Partial completion", "Verification repair", "Reviewer disagreement", "Changed acceptance check", "Stale evidence", "Subagent overspending", "Provider outage", "Interrupted operation", "Deadline reached", "Checkpoint recovery", "Efficient completion"];
// One accelerated, deterministic controller for the execution workshop.
// Integers are cents. No service calls, external approvals or real writes.
const exProfiles=['Supervised','Standard','Autonomous','Custom'];
const exCommands={...lcCommands,execution:'Manage execution',autonomy:'Autonomy profile',budget:'Task budget',pause:'Suspend execution',resume:'Unpause execution',watchdog:'Watchdog',interventions:'Pending interventions',escalate:'Request intervention',handoff:'Task handoff',verification:'Verification requirements',retry:'Try execution again'};
const exTabs=['Overview','Budgets','Watchdog','Verification','Intervention'];
function exRegister(){
 pref('Execution','execution.profile','Execution profile',exProfiles,'Standard','Control routine decisions independently of permissions.','autonomy','sau');
 for(const [k,name,max,base] of [['cents','Task ceiling in cents',999999,0],['minutes','Deadline in minutes',10080,0],['attempts','Failure threshold',10,3],['repairs','Repair cycles',5,2]]){
  pref('Execution','execution.'+k,name,[k==='attempts'?1:0,max],base,k==='attempts'||k==='repairs'?'Stop after the configured number of attempts.':'Zero leaves this constraint unset.','limits','sau')
 }
 argumentProviders.budget={label:'Allocation in USD',verb:'Review',freeText:true,suggest:(s,q)=>exAmount(q)?[{name:pfMoney(exAmount(q)),value:exAmount(q),note:'Review total task ceiling'}]:[],run:(s,a)=>exOpen(s,'budget',a.value)};
 argumentProviders.autonomy={label:'Execution profile',verb:'Review',suggest:()=>exProfiles.map(name=>({name,value:name,note:'Review profile change'})),run:(s,a)=>exOpen(s,'autonomy',a.value)}
}
function exAmount(str){
 const m=/^\$?(\d{1,4})(?:\.(\d\d?))?(?:usd)?$/i.exec(str||'');
 return m?Number(m[1])*100+Number((m[2]||'').padEnd(2,'0')):0
}
function exFlag(k,v){
 if(k==='--profile')return exProfiles.some(x=>x.toLowerCase()===v?.toLowerCase())?'execution.profile='+v:false;
 if(k==='--budget')return exAmount(v)?'execution.cents='+exAmount(v):false;
 if(k==='--deadline'){const m=/^(\d+)(m|h)$/.exec(v),n=m&&+m[1]*(m[2]==='h'?60:1);return n>0&&n<=10080?'execution.minutes='+n:false}
}
const exPref=(v,k)=>prefValue(v,'execution.'+k);
function exNew(v){
 return {phase:'Ready',profile:exPref(v,'profile'),cap:exPref(v,'cents'),seconds:0,deadline:exPref(v,'minutes')*60,hold:false,auto:false,clock:0,checks:[],failures:0,repairs:0,watch:'Healthy',route:'Project default',savings:0,reserve:0,steps:[],pos:0,notes:[],attempts:exPref(v,'attempts'),maxRepair:exPref(v,'repairs')}
}
function exGet(v){
 const x=v.ex??=exNew(v);
 if(!x.sim&&!x.record)Object.assign(x,{profile:exPref(v,'profile'),cap:x.override??exPref(v,'cents'),deadline:exPref(v,'minutes')*60});
 return x
}
function exPermit(s,v,text){
 let x=exGet(v);if(x.task&&x.task!==v.cx?.id&&!x.sim)x=v.ex=exNew(v);
 const r=v.proofs?.[v.cx?.id],used=r?.cents||0;
 if(x.sim){s.notice='Start a new session for a prompt';return false}
 if(x.cap&&used+8>x.cap){
  x.hold=true;x.phase='Blocked';x.reason='Reserve 8 cents before dispatch';x.request='Increase task allocation';setDraft(v,text||'');exOpen(s,'budget');return false
 }
 return true
}
function exStarted(s,v,t){
 const x=exGet(v);
 if(x.task&&t.id!==x.task){x.seconds=0;x.cap=exPref(v,'cents')}
 Object.assign(x,{task:t.id,record:v.proofs[t.id],phase:'Running',hold:false,reserve:7,request:'',reason:'',profile:exPref(v,'profile'),started:Date.now(),deadline:exPref(v,'minutes')*60});
 if(x.cap)x.record.limit=x.cap;exSync(v)
}
function exFinished(v,j){
 const x=v.ex;if(!x||!x.record)return;
 x.phase=x.record.outcome;x.reserve=0;x.hold=false;x.seconds=x.record.seconds||0;x.started=null;
 x.checks=[['Export suite',x.record.check]];x.request='';x.reason='';exSync(v)
}
const exActive=x=>['Running','Recovering','Verifying','Waiting'].includes(x.phase)&&!x.hold;
function exEvent(x,type,name,result,extra={}){
 if(!x.record)return;
 const e=pfLog(x.record,type,name,result,extra);
 x.notes.push(e);return e
}
function exSync(v){
 const x=v.ex,r=x.record;if(!r)return;
 r.outcome=x.phase;r.seconds=x.seconds;r.limit=x.cap||undefined;
 r.execution={fixture:!!x.sim,profile:x.profile,route:x.route,reserve:x.reserve,deadline:x.deadline,watch:x.watch,checks:x.checks,request:x.request||null,avoidedTokens:x.savings};
 if(!x.sim)return;
 r.execution.accounting=x.pool.snapshot();
 v.cost=(r.cents/100).toFixed(2);v.status=exActive(x)?'Running':'Saved';
 v.turns[0][1]=x.reason||(x.notes.at(-1)?.name||x.phase)+' · '+(x.notes.at(-1)?.result||'');
 r.issues=[x.reason,x.watch==='Healthy'?'':x.watch].filter(Boolean)
}
function exBlock(v,phase,reason,request=''){
 const x=v.ex;Object.assign(x,{phase,reason,hold:true,request,auto:false});
 exEvent(x,'Intervention',reason,request||phase);exSync(v)
}
function exPlan(i){
 const special=[
 [],['approve'],['threshold'],['empty'],['request'],['fallback'],['wait','reset'],['protected'],['loop'],['reads'],['output'],['advisor'],['denial'],['authority'],['lead'],['human'],['partial'],[],[],[],[],['child'],['outage','reset'],['crash','reconcile'],['deadline'],[],['cache','output']
 ][i];
 return ['inspect',...special,'edit',...(i===25?['rollback','edit']:[]),...(i===17?['fail','repair']:[]),...(i===19?['changed']:[]),'test',...(i===20?['stale','test']:[]),...(i===18?['reject','repair','test']:[]),'review','accept']
}
function exLaunch(s,v,i){
 v.cxDemo=true;v.title=exNames[i];v.pfIdentity=s.identity;v.turns=[['Fix CSV quoting and preserve JSON columns.','Preparing checks.']];
 const t=cxTask(v);t.name='Fix CSV quoting and preserve JSON columns';
 const r=pfNew(v,t);v.proofs={[t.id]:r};Object.assign(r,{coverage:'Workshop tools',sandbox:'Enforced',cents:0,tokens:0});
 const x=v.ex=Object.assign(exNew(v),{sim:true,scenario:i,phase:'Running',record:r,profile:prefLocked(v,'execution.profile')?exPref(v,'profile'):i===1?'Supervised':'Autonomous',cap:exPref(v,'cents')||500,deadline:i===24?45:exPref(v,'minutes')*60||1800,route:'Gemini · subscription',steps:exPlan(i),reserve:75,checks:[['Export suite','Pending'],['Independent review','Pending']],owner:'rig-lead',child:40,initial:0});
 x.pool=allocationOwner(Math.max(1000,x.cap));x.serial=0;
 x.reserve=Math.min(x.cap,75);x.pool.reserve('checks',x.reserve);exEvent(x,'Task',r.objective,x.profile,{sandbox:r.sandbox});exEvent(x,'Budget','Task allocation',pfMoney(x.cap));
 exSync(v);exOpen(s);exStep(s,v);
 if(i!==0)exStep(s,v);
 if([17,18,19,20,25].includes(i)){exStep(s,v);if([18,20].includes(i))exStep(s,v)}
}
function exCharge(v,cents,type,name,result,actor='Main',verification=false){
 const x=v.ex,r=x.record;
 if(cents<0||r.cents+cents+(verification?0:x.reserve)>x.cap){
  exBlock(v,'Blocked','Insufficient allocation · '+pfMoney(cents)+' required','Increase task allocation');return false
 }
 const covered=verification?Math.min(x.reserve,cents):0;
 const id='call-'+(++x.serial);
 if(!x.pool.reserve(id,cents-covered)){exBlock(v,'Blocked','Owner allocation unavailable');return false}
 // Settle only consumed amounts. Outstanding check capacity stays reserved.
 if(covered){
  x.pool.settle(x.checkId||'checks',covered);x.reserve-=covered;
  x.checkId='checks-'+x.serial;x.pool.reserve(x.checkId,x.reserve)
 }
 x.pool.settle(id,cents-covered);
 r.cents+=cents;r.tokens+=cents*32;
 lcMeter(v,x.route,actor,null,null,cents,'scenario');
 return exEvent(x,type,name,result,{actor,cents,version:r.version})
}
function exStep(s,v){
 const x=v.ex;if(!x?.sim||!exActive(x))return;
 const r=x.record,k=x.steps[x.pos];if(!k)return;
 if(s.restricted||s.policyHold||cagePaused(v)){exBlock(v,'Paused','Required policy unavailable');return}
 if(x.seconds>=x.deadline||k==='deadline'){x.seconds=x.deadline;exBlock(v,'Stopped','Deadline reached');return}
 if(k==='edit'&&v.permission===1){exBlock(v,'Blocked','Plan mode prevents editing');return}
 if(k==='edit'&&x.profile==='Supervised'&&!x.approved){exBlock(v,'Blocked','Review proposed CSV edit','Approve workspace edit');return}
 x.phase='Running';x.seconds=Math.min(x.deadline,x.seconds+15);
 const log=(...args)=>exEvent(x,...args),spend=(...args)=>exCharge(v,...args);
 switch(k){
 case 'inspect':
  if(!spend(12,'Explore','zexplore refs write_record','3 targeted excerpts'))return;break;
 case 'approve':case 'human':case 'authority':
  x.pos++;exBlock(v,'Blocked',k==='authority'?'No permission for generated fixture':k==='human'?'Choose compatibility behaviour':'Review proposed CSV edit',k==='human'?'Preserve legacy CSV headers?':k==='authority'?'Allow one fixture write?':'Approve workspace edit');return;
 case 'lead':log('Intervention','Choose compatible headers','Resolved within delegated scope',{actor:'rig-lead'});break;
 case 'threshold':if(!spend(Math.max(0,Math.floor(x.cap*.74)-r.cents),'Budget','70% review','Prioritise required work'))return;break;
 case 'empty':case 'request':
  if(!spend(x.cap-r.cents-x.reserve,'Build','Compatibility work','Build allocation used'))return;
  if(k==='empty'&&!spend(x.reserve,'Verification','Baseline checks','No budget remaining','Tester',true))return;
  x.pos++;exBlock(v,'Blocked',k==='empty'?'Budget exhausted':'More work than available allocation','Increase task allocation');return;
 case 'protected':case 'fallback':
  x.route=k==='protected'?'Local · approved':'Claude · subscription';
  log('Routing',k==='protected'?'Premium pool reserved':'Gemini limit reached',x.route);break;
 case 'wait':case 'outage':
  x.phase='Waiting';x.route='Waiting · no inference';log('Provider',k==='wait'?'Reset in 2 minutes':'Shared backoff · 120s','Suspended until available');break;
 case 'reset':
  x.seconds=Math.min(x.deadline,x.seconds+105);x.route='Gemini · subscription';log('Provider','Capacity available','Resumed');break;
 case 'loop':
  while(x.failures<x.attempts){if(!spend(10,'Retry','cargo test · unchanged','Failed'))return;x.failures++}
  x.watch=x.failures+' identical failures';x.pos++;exBlock(v,'Blocked','Retry limit reached','Review alternate strategy');return;
 case 'reads':case 'cache':
  x.savings+=7200;x.watch='3 repeated reads suppressed';log('Efficiency','3 × 2,400 unchanged tokens','Used active context references');break;
 case 'output':x.savings+=15700;log('Efficiency','16k token build log','300 token excerpt · full output retained');break;
 case 'advisor':x.watch='No progress · consulted advisor';if(!spend(22,'Advisor','Focused diagnostic','Use CSV field escaping','Advisor'))return;break;
 case 'denial':log('Policy','Network · registry','Denied',{policy:'Network off'});log('Recovery','Use approved local dependencies','Offline cache hit');break;
 case 'partial':x.pos++;exBlock(v,'Partial','Missing upstream fixture','Request missing dependency');return;
 case 'child':
  log('Delegation','Tester requested $0.60','Denied · $0.40 child ceiling',{actor:'Tester'});
  x.watch='Child allocation protected';x.pos++;exBlock(v,'Blocked','Tester cannot exceed its ceiling','Use narrower test plan');return;
 case 'crash':x.phase='Recovering';log('Recovery','Interrupted PR creation','Outcome unknown · no replay');break;
 case 'reconcile':r.effects.push('Existing PR #82');log('External','Found PR #82','Reconciled · no duplicate');break;
 case 'edit':
  if(!spend(36,'Build','Quote CSV fields','Updated workspace'))return;
  log('Policy','Edit · '+pfCSV,'Allowed',{policy:x.approved?'One-time approval':'Workspace write'});x.approved=false;log('Dispatch','Edit · '+pfCSV,'Started');pfEdit(r);break;
 case 'rollback':
  x.phase='Recovering';pfPoint(r,'Before automatic recovery');r.files=[];r.version++;r.check='Stale';log('Recovery','Revert owned edit','Baseline restored · retry alternative');break;
 case 'fail':case 'reject':case 'changed':case 'stale':
  x.phase='Recovering';r.check=k==='stale'?'Stale':'Failed';
  if(k==='stale'){r.version++;x.checks[0][1]='Stale';log('Verification','Input changed','Rerun affected suite');break}
  if(k==='changed'){x.pos++;x.watch='Required check changed';exBlock(v,'Blocked','Mandatory test removed','Restore required test');return}
  if(!spend(10,'Verification',k==='fail'?'Export suite':'Reviewer · missing CRLF case','Failed',k==='fail'?'Tester':'Reviewer',true))return;
  x.checks[k==='fail'?0:1][1]='Failed';break;
 case 'repair':
  if(x.repairs>=x.maxRepair){exBlock(v,'Failed','Repair limit reached');return}
  if(!spend(24,'Repair','Correct CRLF handling','Recheck required'))return;
  x.repairs++;r.version++;r.check='Stale';x.checks.forEach(c=>c[1]='Pending');break;
 case 'test':case 'review':{
  x.phase='Verifying';const test=k==='test',actor=test?'Tester':'Reviewer';
  const e=spend(test?25:30,'Verification',test?'Existing export suite':'Independent review',test?'24 passed':'Accepted',actor,true);if(!e)return;
  r.children.push({actor,result:e.result,event:e.id,ref:e.ref,cents:e.cents,authority:'Read only',limit:40});
  x.checks[test?0:1][1]='Passed';r.check=test?'Checks passed':'Independently reviewed';break
 }
 case 'accept':
  if(x.checks.some(c=>c[1]!=='Passed')){exBlock(v,'Failed','Outstanding checks');return}
  x.phase='Completed';x.auto=false;x.pool.settle(x.checkId||'checks',0);x.reserve=0;r.check='Acceptance verified';pfPoint(r,'Task boundary');log('Outcome','Acceptance verified','Completed · 2 required checks passed');break
 }
 const threshold=[100,95,85,70].find(n=>r.cents*100>=n*x.cap)||0;
 if(threshold>(x.threshold||0)){
  x.threshold=threshold;
  log('Budget',threshold+'% threshold',threshold===100?'No new spending':threshold>=95?'Protect verification':threshold>=85?'Limit discretionary work':'Review remaining work')
 }
 x.pos++;exSync(v)
}
function exTick(s){
 s.exLive=false;
 for(const v of s.list){
  const x=v.ex;if(!x)continue;
  if(x.sim&&x.auto&&exActive(x)){s.exLive=true;if(++x.clock>=12){x.clock=0;exStep(s,v);lcSave(s,v)}}
  if(!x.sim&&x.started&&!x.hold&&x.deadline&&Date.now()-x.started>=x.deadline*1000)exBlock(v,'Paused','Deadline reached')
 }
}
