// Offline zcage workshop. All actor / resource pairs come from scripted operations.
// The decision journal is separate from prompts, input recall and model context.
const editPath='src/report/csv.rs',netTarget='crates.io:443';
const cageLevels=['Enforcing','Reduced','Unavailable'];
const modeRank=[1,0,2];
const modeKey=s=>'zrig-modes-v1-'+s.identity+(s.first?'-first':'');
function saveMode(s,v){
 if(!s.store?.drafts)return;
 const data=s.modes??={items:{}};
 data.items[v.id]={id:v.id,root:v.root,ref:v.ref,permission:v.permission||0};
 data.last=v.id;
 try{s.store.setItem(modeKey(s),JSON.stringify(data))}
 catch{s.notice='Mode active · Could not save for restart'}
}
function loadModes(s){
 s.modes={items:{}};s.continueId=null;
 if(!s.store?.drafts)return;
 try{
  const saved=JSON.parse(s.store.getItem(modeKey(s))||'null');if(!saved)return;
  for(const item of Object.values(saved.items)){
   const {id,permission,root}=item;
   if(!Number.isSafeInteger(id)||id<0||id>1000000||![0,1,2].includes(permission)||![defaultRoot,'~/dev/zterm'].includes(root))continue;
   let v=s.list.find(x=>x.id===id);
   if(!v&&id>=7){
    v=newRecord(s,null);Object.assign(v,{id,root,ref:item.ref==='display'?'display':'main',title:'Recovered session '+id})
   }
   if(!v||v.root!==root)continue;
   v.permission=permission;s.modes.items[id]=item;
   if(permission===1&&!v.job&&v.status==='Running')v.status='Saved';
   if(id===saved.last)s.continueId=id
  }
 }catch{s.notice='Could not restore permission modes'}
}
const cageStatus=v=>v.cage||0;
const cagePaused=v=>cageStatus(v)===2||cageStatus(v)===1&&v.permission!==1&&
 !(v.job?.state==='running'&&['plan','tour'].includes(v.job.kind));
function ruleFor(s,v,actor,action,target){
 if(cageStatus(v)===2)return ['Blocked','Host · Sandbox unavailable','Restore zcage before running tools.'];
 if(action==='Connect')return ['Blocked','Project · Tool network blocked','Try cached dependencies or ask the project owner.'];
 if(action==='Edit'&&target!==editPath&&!demoCheckouts.get(v.root)?.some(f=>f.path===target&&f.kind==='text'))return ['Blocked','Project · Outside workspace','Choose a file in the workspace.'];
 if(['Edit','Run'].includes(action)){
  if(cageStatus(v)===1)return ['Blocked','Host · Read-only fallback','Restore full isolation to run commands or edit.'];
  if(v.permission===1)return ['Blocked','Session · Plan','Change mode to continue with edits or commands.']
 }
 if(action==='Edit'){
  if(v.permission===2)return ['Allowed','Session · Auto','Workspace edit permitted by the current mode.'];
  if(v.grant?.actor===actor&&v.grant.action===action&&target===v.grant.resource)
   return ['Allowed','User · Session grant','This actor and file have an active edit grant.'];
  return ['Ask','Session · Ask to edit','This edit requires your approval.']
 }
 return ['Allowed',action==='Run'?'Project · Sandboxed commands':'Project · Workspace read',
  action==='Run'?'Runs with workspace limits. Tool network stays blocked.':'Read access inside this checkout.']
}
function journal(s,v,actor,action,resource,result,policy,reason,extra={}){
 const log=v.audit??=[];
 const ev={id:log.length+1,time:new Date().toISOString(),turn:v.turns.length,actor,action,resource,result,policy,reason,
  mode:permissions[v.permission||0],sandbox:cageLevels[cageStatus(v)],...extra};
 log.push(ev);pfObserve(v,ev);return ev
}
function decide(s,v,action,resource,actor=s.identity){
 return journal(s,v,actor,action,resource,...ruleFor(s,v,actor,action,resource))
}
function recordApproval(s,v,answer){
 const allowed=s.pick!==1,grant=s.pick===2;
 const ev=journal(s,v,s.identity,'Edit',editPath,grant?'Granted':allowed?'Allowed':'Denied',
  grant?'User · Session grant':allowed?'User · Once':'User · Denied',
  grant?'Future edits to this file by this agent only.':allowed?'You approved this single edit.':'You denied this edit.',
  {via:s.approvalVia||(answer.includes('iPhone')?'phone':'terminal')});
 if(grant){v.grant=ev;s.continueId=v.id;saveMode(s,v)}
}
function changeMode(s,v){
 const old=v.permission||0,next=s.permIndex;
 if(prefLocked(v,'permissions.mode')){s.overlay='';s.notice='Organization policy locks Plan';return}
 v.settings.session['permissions.mode']=permissions[next];
 v.permission=next;s.continueId=v.id;s.overlay='';s.notice='Mode · '+permissions[next];
 if(old!==next)journal(s,v,s.identity,'Mode',permissions[next],'Changed','User · This session',permissions[old]+' → '+permissions[next]);
 saveMode(s,v);
 if(next===1){
  if(s.waiting==='approve'||s.waiting==='blocked')s.waiting='';
  if(v.job?.state==='running'&&!['plan','tour'].includes(v.job.kind)){
   finishWork(s,v,'Switched to Plan. Earlier actions stand. Further execution stopped.',true)
  }else if(!v.job&&v.status==='Running'){v.status='Saved';s.streaming=false;v.playSample=false}
 }
}
function cageChange(s,v,level){
 if(cageStatus(v)===level)return;
 v.cage=level;
 journal(s,v,'zcage','Isolation',v.root,level===2?'Paused':level===1?'Reduced':'Restored','Host · Demo isolation',
  ['Full sandbox restored.','Command isolation offline. Read-only work only.','Tools paused until sandbox recovery.'][level]);
 s.notice=level?'':'zcage restored'
}
function networkCase(s,v,needsHelp){
 if(!s.provider||s.confirm||s.mode!=='chat'||s.overlay&&s.overlay!=='permission'||s.waiting&&s.waiting!=='blocked')return;
 if(cageStatus(v)||v.permission===1){openPermissions(s,'details');return}
 if(v.job?.state!=='running'||['tour','plan'].includes(v.job.kind)){
  if(v.job?.state==='running'){s.notice='Finish the current read first';return}
  startJob(s,v,'Run the CSV export tests.')
 }
 const j=v.job;s.overlay='';s.focus=-1;s.agent=0;
 if(!j.blocks)decide(s,v,'Run','cargo test');
 const denied=decide(s,v,'Connect',netTarget);
 j.blocks=(j.blocks||0)+1;j.denial=denied.id;
 if(needsHelp||j.stuck){
  j.stuck=true;denied.reason='Dependency missing from cache. Supply it or skip tests.';
  v.turns.at(-1)[1]='No cached dependency. I need your help to proceed.';
  requestFocus(s,'blocked')
 }else{
  j.offline=true;v.turns.at(-1)[1]='I’ll retry using the local Cargo cache.'
 }
}
function openPermissions(s,page='mode',index=current(s).permission||0){
 if(['approve','ask'].includes(s.overlay))s.waiting=s.overlay;
 s.overlay='permission';s.permIndex=index;s.perms={page,stack:[],selected:current(s).audit?.at(-1)?.id||0};
 s.focus=-1;s.notice=''
}
function exportDecisions(s,v){
 const data={format:'zrig.workshop.decisions.v1',simulated:true,exportedAt:new Date().toISOString(),
  agent:s.identity,session:v.id,workspace:v.root,decisions:v.audit||[]};
 const name='zrig-decisions-'+v.id+'-'+Date.now()+'.json';
 try{
  if(!s.store?.writeAudit)throw Error();
  s.store.writeAudit(name,JSON.stringify(data,null,2)+'\n');
  s.perms.file=name
 }catch{s.perms.failed=true}
}
function permissionsKey(s,v,k){
 const p=s.perms,which=p.page,log=v.audit||[],ch=k.length===1?k.toLowerCase():k;
 const go=page=>{p.stack.push(which);p.page=page};
 const back=()=>{if(p.stack.length)p.page=p.stack.pop();else s.overlay=''};
 if(/^F(?:[1-9]|10)$/.test(k)||k==='prefix'||k==='show'||k==='slashDemo')return false;
 if(k==='Escape'){back();return true}
 if(which==='mode'){
  if(k.startsWith('chooseItem:')){s.permIndex=+k.slice(11);k='Enter'}
  if(['ArrowUp','ArrowLeft','ArrowDown','ArrowRight'].includes(k))s.permIndex=(s.permIndex+(['ArrowUp','ArrowLeft'].includes(k)?2:1))%3;
  if(k==='Enter'){
   if(modeRank[s.permIndex]>modeRank[v.permission||0])go('confirm');else changeMode(s,v)
  }else if(k===' '||k==='Space')go('details')
 }else if(which==='confirm'){
  if(ch==='y')changeMode(s,v)
 }else if(which==='details'){
  if(ch==='p')go('policy');
  if(ch==='z'&&v.cage)cageChange(s,v,0)
 }else if(which==='grants'&&v.grant){
  if(ch==='r')go('revoke');
  if(k==='Enter'){p.selected=v.grant.id;go('record')}
 }else if(which==='revoke'){
  if(ch==='y'&&v.grant){
   const grant=v.grant;delete v.grant;
   journal(s,v,s.identity,'Edit',grant.resource,'Revoked','User · Session grant','Revoked for future edits.',{grant:grant.id});
   p.revoked=true;back()
  }
 }else if(which==='log'){
  if(k.startsWith('decision:')){p.selected=+k.slice(9);k='Enter'}
  const keys=['ArrowDown','ArrowUp','Home','End','PageDown','PageUp'];
  if(log.length&&keys.includes(k))p.selected=log.length-selectRow(k,log.length,log.length-(p.selected||log.length),5);
  if(k==='Enter'&&log.length){p.selected||=log.length;go('record')}
 }else if(which==='record'){
  if(ch==='p')go('policy')
 }else if(which==='need'){
  if(ch==='s'&&!v.cage){
   journal(s,v,s.identity,'Run','cargo test','Skipped','User · Skip tests','Testing skipped. No test result reported.');
   finishWork(s,v,'Tests skipped. Network access stayed blocked.',true);s.overlay=''
  }
  if(ch==='c'&&!v.cage){
   v.job.stuck=false;v.job.offline=true;v.job.request='';s.waiting='';s.overlay='';
   journal(s,v,s.identity,'Cache','Cargo dependency','Supplied','User · Demo cache','A local copy is now available.');
   v.turns.at(-1)[1]='I’ll retry from the updated local cache.'
  }
 }else if(which==='export'&&k==='Enter'&&!p.file&&!p.failed)exportDecisions(s,v);
 if(['mode','details','policy','grants','need'].includes(which)){
  if(ch==='g'&&which!=='grants')go('grants');
  if(ch==='d'){p.selected=log.length;go('log')}
 }
 return true
}
function drawPermissions(s,{frame,line,put,end,band,clip}){
 const v=current(s),p=s.perms,stage=p.page,health=cageStatus(v),tone=[mint,amber,red][health],status=cageLevels[health];
 const label='zcage · '+status,mode=v.permission||0,grant=v.grant,log=v.audit||[];
 const row=(n,key,text,c=fg)=>{put(5,n,key,dim);put(22,n,clip(text,49),c,1)};
 const key=(x,t,id,c=sky)=>put(x,16,t,c,1,null,id);
 const back=(t='Esc Back')=>end(16,t,dim,'Escape');
 const currentMode=permissions[mode],target=permissions[s.permIndex];
 const picked=log[(p.selected||log.length)-1];
 const resultTone=r=>['Blocked','Denied','Paused','Revoked'].includes(r)?red:['Ask','Reduced','Skipped'].includes(r)?amber:r==='Granted'?purple:mint;
 if(stage==='mode'){
  frame('Permissions','This session',tone);
  put(5,6,'Edit mode',dim);end(6,'Applies inside the sandbox',dim);
  for(const [i,name,desc] of [[0,'Ask to edit','Ask before edits without a grant.'],[1,'Plan','Read and propose changes only.'],[2,'Auto','Apply permitted edits without asking.']]){
   const on=i===s.permIndex;
   line(7+i,on,'chooseItem:'+i);put(7,7+i,name,on?sky:fg,on);
   put(23,7+i,desc,on?fg:dim);if(i===mode)end(7+i,'✓ Active',mint)
  }
  band(11,4,68,navy,'Space');put(5,11,'▣ zcage',tone,1);end(11,status,tone);
  row(12,'Workspace',v.root);row(13,'Tool network','Blocked',amber);
  if(health)row(14,'Protection',health===1?'Read only · Command isolation offline':'Execution paused · Restore zcage',tone);
  else row(14,'Session grants',grant?'1 file':'None',grant?purple:dim);
  put(5,16,'↑ ↓',dim);key(10,'Enter Apply','Enter',mint);key(23,'Space Sandbox','Space');key(39,'G Grants','g',purple);key(49,'D Decisions','d');back()
 }else if(stage==='confirm'){
  frame('Expand permissions?',v.root,amber);
  row(7,'Current',currentMode);row(8,'Proposed',target,amber);
  if(mode===1)put(5,10,'The agent can run commands allowed by the project.',fg);
  put(5,11,s.permIndex===2?'Permitted edits will run without approval.':'Edits will ask unless covered by a session grant.',fg);
  put(5,13,'Tool network and writes outside the workspace stay blocked.',dim);
  put(5,14,health?'Host restrictions remain in effect.':'Only this session changes.',dim);
  key(5,'Y Confirm','y',amber);back('Esc Cancel')
 }else if(stage==='details'){
  frame('Sandbox',label,tone);put(5,6,'Current access',sky,1);end(6,s.identity+' · '+currentMode,fg);
  row(7,'Read',health===2?'Paused':'Workspace and toolchain');
  row(8,'Edit',health||mode===1?'Blocked':mode===2?'Auto in workspace':'Ask in workspace'+(grant?' · 1 grant':''));
  row(9,'Commands',health||mode===1?'Blocked':'Run inside sandbox');
  row(10,'Tool network','Blocked',amber);row(11,'Writes elsewhere','Blocked',amber);
  row(12,'Subagents','Same limits · No inherited grants',purple);
  band(14,4,68,navy,'p');put(5,14,health===2?'Host · Unavailable':health?'Host · Read only':'Project · '+fileName(v.root),tone,1);end(14,'P View rules',sky,'p');
  key(5,'G Grants','g',purple);key(16,'D Decisions','d');
  if(health)key(30,'Z Restore demo','z',mint);back('Esc Permissions')
 }else if(stage==='policy'){
  frame('Policy sources','Read only',sky);
  row(7,'Host',health===2?'Unavailable · All execution paused':health?'Command isolation offline · Read only':'Sandbox enforced',tone);
  row(8,'Project',v.root+' · Workspace and toolchain reads');
  row(9,'Project','Block writes outside workspace');
  row(10,'Project','Block outbound tool connections');
  row(11,'Session',currentMode+(mode===1?' · No edits or commands':''));
  row(12,'User',grant?'Edit '+grant.resource+' · '+grant.actor:'No exceptions');
  put(5,14,'Grants cannot override project or host restrictions.',dim);
  key(5,'D Decisions','d');back()
 }else if(stage==='grants'){
  frame('Session grants',grant?'1 active':'None',purple);
  put(5,6,'Only '+s.identity+' in this session. Expires on exit.',dim);
  if(grant){
   line(8,true,'Enter');put(7,8,grant.action,purple,1);put(16,8,grant.resource,fg,1);end(8,'This session',mint);
   row(10,'Granted by','You · Turn '+grant.turn);row(11,'Applies to','This file only');row(12,'Subagents','Excluded');
   put(5,14,mode||health?'The current mode or host restriction takes precedence.':'Revoking restores the prompt for future edits.',dim);
   key(5,'R Revoke…','r',amber);key(20,'Enter View request','Enter')
  }else put(5,10,p.revoked?'Grant revoked. Prior edits are unchanged.':'No temporary grants in this session.',p.revoked?mint:fg);
  key(42,'D Decisions','d');back()
 }else if(stage==='revoke'){
  frame('Revoke edit access?','This session',amber);row(8,'Agent',s.identity);row(9,'File',grant?.resource||editPath);
  put(5,11,'Existing edits stay. Future edits use the current mode.',fg);
  if(mode===2)put(5,13,'Auto still permits workspace edits without prompting.',amber);
  key(5,'Y Revoke','y',amber);back('Esc Cancel')
 }else if(stage==='log'){
  frame('Decisions',log.length+' · This session',sky);
  put(6,6,'Turn   Actor        Action    Resource',dim);end(6,'Result');
  const index=log.length-(p.selected||log.length),start=Math.max(0,Math.min(index-2,log.length-5));
  log.slice().reverse().slice(start,start+5).forEach((e,i)=>{
   const y=7+i;line(y,e===picked,'decision:'+e.id);
   put(6,y,String(e.turn),dim);put(13,y,clip(e.actor,12),fg);put(26,y,e.action,fg);
   put(36,y,clip(e.resource,24),fg);end(y,e.result,resultTone(e.result))
  });
  if(picked){
   const c=resultTone(picked.result);
   band(12,4,68,c===red?wine:navy);put(5,12,clip(picked.policy,48),c,1);end(12,picked.time.slice(11,19)+' UTC',dim);
   put(5,13,clip(picked.reason,65),fg);
   put(5,14,'#'+picked.id+' · '+picked.mode+' · '+picked.sandbox,dim);
   put(5,16,'↑ ↓ Select',dim);key(18,'Enter Details','Enter');key(34,'F5 Output','F5')
  }else put(5,9,'No decisions yet. Run a prompt to see its activity.',dim);
  back()
 }else if(stage==='record'&&picked){
  frame('Decision #'+picked.id,'Turn '+picked.turn+' · '+picked.result,resultTone(picked.result));
  row(6,'Time',picked.time);row(7,'Actor',picked.actor);
  row(8,'Action',picked.action+' · '+picked.resource);
  row(9,'Rule',picked.policy);row(10,'At the time',picked.mode+' · '+picked.sandbox);
  put(5,12,clip(picked.reason,66),fg);
  if(picked.action==='Connect')put(5,14,'Only the project owner can change this network rule.',dim);
  if(picked.result==='Granted')put(5,14,'Session only · Subagents excluded · Chosen in Details',dim);
  key(5,'P Current rules','p');back()
 }else if(stage==='need'){
  frame('Needs you','Network blocked',amber);
  put(5,7,'Cargo needs a dependency missing from the local cache.',fg,1);
  row(9,'Destination',netTarget);row(10,'Rule','Project · Tool network blocked',red);
  put(5,12,'Supply a cached dependency in the demo or skip this test.',dim);
  put(5,14,'Neither choice changes the network policy.',dim);
  if(!health){key(5,'C Supply cache','c',mint);key(22,'S Skip tests','s',amber)}
  else put(5,16,'Restore zcage first',amber);
  key(40,'D Decisions','d');back('Esc Draft')
 }else if(stage==='export'){
  frame('Export audit log','This session · JSON',sky);
  row(7,'Agent',s.identity);row(8,'Workspace',v.root);row(9,'Decisions',String(log.length));
  put(5,11,'Includes actors, paths, rules, results and UTC timestamps.',fg);
  put(5,12,'Excludes prompts, file contents and tool output.',dim);
  if(p.file)put(5,14,clip(p.file,66),mint,1);
  else if(p.failed)put(5,14,'Export unavailable. Check local storage permissions.',red);
  else put(5,14,s.store?.auditHint||'Save a local JSON file.',sky);
  if(!p.file&&!p.failed)key(5,'Enter Export','Enter',mint);back('Esc Close')
 }
}
