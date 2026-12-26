const pfCaseNames=['Success','Running','Unverified','Repair and retry','Reviewer disagreement','Sandbox denial','Unrestricted','Budget exhausted','Retry loop','Delegated work','Overlapping edits','External effects','Interrupted','Expired records','Restoration'];
const pfCommands={evidence:'Evidence',audit:'Activity ledger',artifacts:'Artifacts',verify:'Verification evidence',checkpoint:'Create checkpoint',checkpoints:'Recovery checkpoints',restore:'Workspace restore preview',proofexport:'Export evidence',proofpin:'Pin or release evidence',prooftask:'Select evidence task',proofhelp:'Evidence shortcuts',proofcopy:'Copy evidence reference',prooffilter:'Filter evidence'};
const pfTabs=['Summary','Activity','Artifacts','Recovery'];
const pfTasks=s=>cxState(current(s)).tasks.map(t=>({name:'#'+t.id+' '+pfSafe(t.name),value:t.id,note:current(s).proofs?.[t.id]?.outcome||'No recorded outcome'}));
function pfRegister(){
 argumentProviders.evidence={label:'Task evidence',verb:'Inspect',suggest:pfTasks,run:(s,a)=>pfOpen(s,'evidence',a.value)};
 argumentProviders.checkpoint={label:'Checkpoint name',verb:'Create',freeText:true,suggest:(s,q)=>q&&q.length<=40&&!kbSecret(q)?[{name:q,value:q,note:'Simulated workspace'}]:[],run:(s,a)=>pfOpen(s,'checkpoint',null,a.value)}
}
function pfOpen(s,action='evidence',id,label){
 const v=current(s);v.pfIdentity=s.identity;const t=cxState(v).tasks.find(x=>x.id===id)||cxTask(v);
 const r=(v.proofs??={})[t.id]??=pfNew(v,t);
 const p=s.pf={r,tab:({audit:1,artifacts:2,checkpoints:3,restore:3,checkpoint:3})[action]||0,index:0,q:'',stack:[],msg:''};
 s.overlay='proof';s.mode='chat';s.openRow=-1;
 if(r.step!=null)s.pfLive=true;
 if(action==='verify')pfSub(p,'Verification');
 if(action==='checkpoint')pfCreate(p,label);
 if(action==='restore')pfSub(p,'Restore preview',r.points.at(-1));
 const k={proofexport:'e',proofpin:'p',prooftask:'t',proofhelp:'?',prooffilter:'/'}[action];if(k)pfKey(s,k);
 if(action==='proofcopy')s.copyProof=r.ref
}
function pfCreate(p,label){
 if(p.r.expired){p.msg='Expired · snapshot unavailable';return}
 pfPoint(p.r,label||'Manual checkpoint');p.index=0;p.msg='Checkpoint created · simulated workspace'
}
function pfSub(p,page,data){
 const {tab,index,q,page:parent,data:item,full}=p;p.stack.push({tab,index,q,page:parent,data:item,full});
 Object.assign(p,{index:0,q:'',page,data,full:false})
}
function pfBack(s){const p=s.pf;if(p.stack.length)Object.assign(p,p.stack.pop());else s.overlay=''}
const pfMoney=n=>n==null?'Unknown':'$'+(n/100).toFixed(2);
function pfRows(s){
 const p=s.pf,{r,data:d}=p,page=p.page||pfTabs[p.tab],a=[];
 const row=(name,value='',next='',item=null,color=fg,ref='')=>a.push({name:String(name),value:String(value),next,item,color,ref});
 const text=(x,c=dim)=>{for(let i=0;i<x.length;i+=63)row(x.slice(i,i+63),'','',null,c)};
 const points=r.points,events=r.events;
 const checks=events.filter(e=>e.type==='Verification'),policy=events.filter(e=>e.type==='Policy');
 const cost=pfMoney(r.cents),pace=r.tokens==null?'Tokens unknown':r.tokens.toLocaleString('en-US')+' tokens';
 const event=e=>row(e.time.slice(11,19)+'  '+e.name,e.result,'Operation',e,e.result==='Denied'||e.result==='Failed'?amber:fg,e.ref);
 if(page==='Workshop scenarios')pfCaseNames.forEach((x,i)=>row(x,'Open','!case',i));
 else if(page==='Summary'&&r.coverage==='Unknown'&&!events.length){
  text('No recorded activity for this task.',sky);
  text('Run a task to collect evidence or press t to choose one.');
  text('Workshop scenarios are available with Ctrl+K V.')
 }else if(page==='Summary'){
  for(const issue of r.issues)row('! '+issue,'Inspect','@1',null,amber);
  row('◇ Verification',r.check,'Verification',null,['Unverified','Failed','Stale'].includes(r.check)?amber:mint);
  row('◆ Changes',r.expired?'Expired':r.files.length?'1 file   +2 −1':r.coverage==='Unknown'?'Unknown':'No recorded edits','@2');
  if(r.effects.length)row('↗ External effects',r.effects.length,'External effects');
  row('◈ Containment',r.sandbox,'Containment',null,r.sandbox==='Unrestricted'?amber:fg);
  row('◇ Policy',r.expired?'Expired':policy.length+' decisions · '+policy.filter(e=>e.result==='Denied').length+' denied','Policy');
  
  row('◫ Recovery',points.length+' checkpoints','@3');
  row('◇ Usage',pace+' · '+cost+(r.limit?' / '+pfMoney(r.limit):''),'Usage',null,sky);
  if(r.children.length)row('◇ Delegated work',r.children.length+' assignments','Delegated work');
  row('◎ Coverage',r.coverage,'Coverage');if(!r.effects.length)row('↗ External effects','None recorded','External effects')
 }else if(page==='Activity'){
  const groups=[];
  for(const e of events){let g=groups.at(-1);if(!g||g[0].type!==e.type)groups.push(g=[]);g.push(e)}
  for(const g of groups.reverse())if(g.length===1)event(g[0]);else row(g[0].time.slice(11,19)+'  '+g[0].type,g.length+' operations','Group',g,sky,g[0].ref)
 }else if(page==='Group')d.forEach(event);
 else if(page==='Operation'){
  for(const [k,v] of Object.entries(d))if(k!=='ref')text(k+'  '+v,k==='name'?mint:fg);
  text(d.ref,sky)
 }else if(page==='Verification'){
  row('Recorded outcome',r.outcome);row('Verification',r.check);
  checks.slice().reverse().forEach(event);
  for(const c of r.children)event(events[c.event-1]);
  row('Inspect record consistency','Enter','Validate',null,sky);
  if(r.scenario!=null&&!r.expired&&r.outcome!=='Running')row('Simulate existing test suite','Enter','Run checks',null,mint);
  else text('F5 opens available session output.')
 }else if(page==='Validate'){
  const ok=pfConsistent(r);
  text(!events.length?'No records to validate':ok?'✓ Event order and local references consistent':'× Invalid event sequence or reference',ok?mint:amber);
  text('Local simulation · no signature or external anchor.');
  text('This check cannot prove the implementation correct.')
 }else if(page==='Run checks'){
  text('Simulate 24 existing export tests on this snapshot.');
  text('No model or shell will run. Review decisions are separate.');
  row('Run simulated checks','Enter','!check',null,mint)
 }else if(page==='Containment'){
  row('Effective sandbox',r.sandbox);row('Coverage',r.coverage);
  text('Scope limited to operations observed by this workshop.');
  events.filter(e=>e.sandbox||e.mode).forEach(event)
 }else if(page==='Policy')policy.forEach(event);
 else if(page==='Usage'){
  row('Task total · illustrative',cost);row('Tokens',pace);
  if(r.limit)row('Budget consumed',Math.round(100*r.cents/r.limit)+'%');
  const parts=events.filter(e=>e.cents);
  if(r.cents!=null)row('Other task work',pfMoney(r.cents-parts.reduce((n,x)=>n+x.cents,0)));
  for(const e of parts)row(e.type+' · '+e.name,pfMoney(e.cents),'Operation',e,fg,e.ref);
  row('Session usage','F6','!usage',null,sky)
 }else if(page==='Delegated work')for(const c of r.children)event(events[c.event-1]);
 else if(page==='Coverage'){
  text(r.ref,sky);text('Coverage · '+r.coverage);
  text('Simulated records · current workshop session only.');
  text('Target retention    Summary 180d    Events 30d');
  text('                    Output 7d      Recovery 7d');
  text('Pin state is illustrative. Export to keep a copy.')
 }else if(page==='Artifacts'||page==='External effects'){
  if(page==='Artifacts'){
   for(const f of r.files)row('M  '+f.path,'+2 −1','Unified diff',f,mint,events[f.event-1].ref);
   if(checks.length)row('Test evidence',checks.length+' records','Verification');
   if(points.length)row('Recovery snapshots',points.length,'@3')
  }
  for(const e of events.filter(e=>e.type==='External'))event(e)
 }else if(page==='Unified diff'){
  text(d.path+' · '+d.actor,sky);text(d.baseline);
  for(const x of d.patch)text(x,x.startsWith('+')?mint:x.startsWith('−')?red:fg)
 }else if(page==='Recovery'){
  for(const pt of points)row('#'+pt.id+'  '+pt.label,pt.time.slice(11,19),'Restore preview',pt,fg,events[pt.event-1].ref);
  if(!r.expired)row('Create checkpoint','Enter','!point',null,sky)
 }else if(page==='Restore preview'){
  if(!d)text('No checkpoint available.',amber);
  else{
   text('#'+d.id+'  '+d.label,sky);
   text(r.version===d.version?'No workspace difference.':d.files.length?'Restore '+pfCSV:'Revert agent edit to '+pfCSV);
   text('Keep pre-existing edits and conversation. Checks go stale.');
   for(const x of r.effects)text('Remains · '+x,amber);
   if(r.overlap||r.coverage==='Incomplete'||r.outcome==='Running')text('Blocked · incomplete coverage, overlap or active work.',amber);
   else if(r.execution?.fixture)text('Managed execution · recovery requires controller review.',amber);
   else if(r.version!==d.version)row('Restore simulated workspace','Enter to confirm','!restore',d,amber)
  }
 }else if(page==='Tasks')for(const t of pfTasks(s))row(t.name,t.note,'!task',t.value);
 else if(page==='Export'){
  for(const level of ['status','summary','detail','full','report'])row(level==='report'?'Readable report':level+' JSON',level==='detail'?'First 10 events':'Preview','Preview',level);
  text('Workshop records only · inspect before sharing.')
 }else if(page==='Preview'){
  for(const x of pfExport(r,d).split('\n'))text(x,fg)
 }else if(page==='Shortcuts'){
  ['← →   Switch section       ↑ ↓   Select','Enter Inspect or expand    Esc   Back','/     Filter               t     Choose task','c     Copy reference       p     Pin or release','e     Export               F6    Session usage','Home  First row            End   Last row','F9    Close                ?     Shortcuts'].forEach(x=>text(x,fg))
 }
 const list=a.filter(x=>(x.name+' '+x.value).toLowerCase().includes(p.q.toLowerCase()));
 p.index=Math.max(0,Math.min(p.index,list.length-1));return list
}
function pfExport(r,d){
 const obj=pfRead(r,d==='report'?'summary':d);
 return d==='report'?Object.entries(obj).map(([k,v])=>k+'  '+v).join('\n'):JSON.stringify(obj,null,2)
}
function pfRef(s){const p=s.pf;return pfRows(s)[p.index]?.ref||p.data?.ref||p.r.ref}
function pfKey(s,k){
 const p=s.pf,r=p.r;p.msg='';
 const rows=pfRows(s);
 if(k==='pfCases'){pfSub(p,'Workshop scenarios');return}
 if(p.edit){
  if(k==='Escape'){p.q='';p.edit=false}
  else if(k==='Enter')p.edit=false;
  else if(k==='Backspace')p.q=p.q.slice(0,-1);
  else if(k.length===1)p.q=(p.q+k).slice(0,32);
  p.index=0;return
 }
 if(k.startsWith('pfRow:')){p.index=+k.slice(6);k='Enter'}
 if(k==='Escape'){if(p.full)p.full=false;else if(p.q)p.q='';else pfBack(s)}
 else if(k==='/')p.edit=true;
 else if(k==='t')pfSub(p,'Tasks');
 else if(k==='?')pfSub(p,'Shortcuts');
 else if(k==='p'){r.pin=!r.pin;p.msg=r.pin?'Pinned for this session':'Pin released'}
 else if(k==='e'&&p.page==='Preview'){
  try{prefsIO(s).export('zrig-evidence-'+Date.now()+(p.data==='report'?'.txt':'.json'),pfExport(r,p.data));p.msg='Exported '+p.data}catch{p.msg='Export unavailable'}
 }
 else if(k==='e')pfSub(p,'Export');
 else if(k==='ArrowRight'||k==='ArrowLeft'||k.startsWith('pfTab:')){
  p.tab=k.startsWith('pfTab:')?+k.slice(6):(p.tab+(k==='ArrowRight'?1:3))%4;
  Object.assign(p,{page:'',q:'',stack:[],index:0,full:false,data:null})
 }
 else if(k==='Enter'){
  const x=rows[p.index];if(!x)return;
  const {next:n,item:d}=x;
  if(n.startsWith('@')){pfSub(p,pfTabs[+n[1]]);p.tab=+n[1]}
  else if(n==='!case')s.pfLaunch='pfCase:'+d;
  else if(n==='!task')pfOpen(s,'evidence',d);
  else if(n==='!usage'){s.overlay='usage';s.sub=''}
  else if(n==='!point')pfCreate(p);
  else if(n==='!restore'){if(pfRestore(r,d)){pfBack(s);p.msg='Restored · checks stale · recovery point saved'}}
  else if(n==='!check'){
   const pass=r.files.length&&!r.overlap;
   r.check=!pass||r.scenario===4?'Failed':'Checks passed';
   pfLog(r,'Verification','Export suite',pass?'24 passed':'1 failed',{source:'Existing tests',version:r.version});pfBack(s);p.msg='Simulation complete · '+r.check
  }
  else if(n)pfSub(p,n,d);else if(p.page)p.full=!p.full
 }else if(k==='n'||k==='N'){const i=rows.findIndex((x,i)=>i>p.index&&x.name.startsWith('@@'));p.index=i<0?0:i}
 else p.index=Math.max(0,Math.min(rows.length-1,p.index+({ArrowUp:-1,ArrowDown:1,PageUp:-7,PageDown:7,Home:-9999,End:9999}[k]||0)))
}
function pfDraw(s,{frame,line,put,end,clip,band}){
 const p=s.pf,r=p.r,rows=pfRows(s),full=p.full,top=full?3:8,size=full?18:8,bottom=full?21:16;
 const page=p.page||pfTabs[p.tab],start=Math.max(0,Math.min(p.index-3,rows.length-size));
 const seconds=(r.seconds||0)+(r.start?Math.floor((Date.now()-r.start)/1000):0);
 const title='F9  Evidence'+(p.page?'  /  '+p.page:'');
 if(full){for(let i=0;i<23;i++)band(i,0,76,night);put(4,1,title,mint,1)}
 else{
  frame(title,(r.pin?'Pinned · ':'')+'Task #'+r.task+' · '+r.outcome+(seconds?' · '+seconds+'s':''));
  if(!p.page){
   let x=5;pfTabs.forEach((tab,i)=>{x=put(x,6,' '+tab+' ',i===p.tab?base:dim,1,i===p.tab?mint:night,'pfTab:'+i)+2})
  }else put(5,6,clip(r.objective,50),sky,1);
  if(rows.length>size)end(6,(p.index+1)+'/'+rows.length);
  put(5,7,p.edit||p.q?'/ '+p.q+(p.edit?'_':''):clip(p.page?page==='Preview'?p.data+' · simulated evidence':page==='Restore preview'?'Review before restoring':'Task #'+r.task+'  /  '+page:r.objective,63),p.edit?amber:p.page?dim:fg,1)
 }
 if(!rows.length)put(6,top+1,p.q?'No matching records':r.expired?'Details expired · summary retained':'No records for this task',dim);
 rows.slice(start,start+size).forEach((x,i)=>{
  const y=top+i,on=start+i===p.index;
  line(y,on,'pfRow:'+(start+i));
  const val=clip(x.value,36);
  put(6,y,clip(x.name,val?63-val.length:64),on&&x.color===fg?sky:x.color,on);
  if(val)end(y,val,x.color===fg?on?sky:dim:x.color)
 });
 put(5,bottom,clip(p.msg||(p.edit?'Type to filter    Enter Apply':page==='Preview'?'e Save export    Enter Expand':p.page?'↑↓ Browse    Enter Inspect / expand':'←→ Tabs   Enter Inspect   t Tasks   e Export   ? Help'),54),p.msg?amber:sky,0,null,page==='Preview'?'e':'');
 end(bottom,'Esc Back',dim,'Escape')
}
