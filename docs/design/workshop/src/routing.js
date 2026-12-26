// Routing workshop. Only fixtures are scheduled. No endpoint receives data.
const rtCommands={providers:'Providers',local:'Local inference',routing:'Routing',profile:'Intelligence profile',advise:'Ask an advisor',evaluate:'Evaluate work',modelescalate:'Escalate model',routingbudget:'Routing budget',benchmark:'Benchmark models'};
const rtProfiles=['Single model','Balanced','Economy','Quality','Private','Offline','Custom'];
const rtRoles=['Primary','Explorer','Builder','Reviewer','Advisor','Planner','Researcher','Tester','Compactor','Summariser','Memory','Retriever','Classifier','Naming','Commit','Explanation','Formatting','Evaluator'];
const rtData=['Prompt','Source','Tool output','Memory','Attachments','Sensitive'];
const rtClasses=['External','External','External','Device','Device','Private','Device'];
const rtSites=['Google','OpenAI','Anthropic','Desktop · AFM','Desktop · MLX','Atlas','Desktop · CPU'];
const rtModels=options.map(a=>a.name);
const rtCaps=[200,100,200,100,200,100,8,32,64,16];
const rtGrades=[4,3,4,5,4,5,1,3,4,2];
const rtHardware=[
 ['Apple AFM','Built in','OS managed','4–8k','Device licence','Apple'],
 ['Qwen 8B','5 GB','7 GB','64k','Apache 2.0 · sample','MLX'],
 ['Qwen 32B','20 GB','26 GB','128k','Apache 2.0 · sample','vLLM'],
 ['Coder 7B','4 GB','6 GB','32k','Review model terms','llama.cpp']
];
function rtRegister(){
 pref('Models','routing.profile','Intelligence profile',rtProfiles,rtProfiles[0],'Select role assignments. Private limits destinations.','local routing advisor','saru','!');
 for(const [k,n,vals,d,h] of [
 ['automatic','Automatic advice',toggleValues,false,'Consult after three similar failures. Two per task.'],
 ['evaluate','Automatic evaluation',toggleValues,false,'Check completed work against acceptance criteria.'],
 ['escalate','Automatic escalation',toggleValues,false,'Promote once after repeated unsuccessful attempts.'],
 ['power','Performance',['Quiet','Balanced','Maximum'],'Balanced','Simulate shared local inference capacity.'],
 ['reserve','Memory reserve',[2,24],8,'Gigabytes to keep free on Desktop.'],
 ['parallel','Concurrent requests',[1,12],4,'Maximum concurrent jobs on Atlas.'],
 ['quota','Subscription reserve',[0,90],10,'Percentage held back for interactive requests.'],
 ['fallback','Automatic fallback',toggleValues,false,'Try the next approved candidate after an outage.']
 ])pref('Models','routing.'+k,n,vals,d,h,'routing local intelligence','saru','a!');
 for(const id of ['advise','evaluate','routing','local','profile'])argumentProviders[id]={label:rtCommands[id],verb:'Review',freeText:true,suggest:(s,q)=>[{name:q||rtCommands[id],value:q,note:({routing:'test · inspect a route without running it',local:'install · status',profile:'Preview assignments',evaluate:'Acceptance criteria',advise:'Ask a focused question'})[id]}],run:(s,a)=>rtOpen(s,id,a.value)}
}
const rtPref=(v,k)=>prefValue(v,'routing.'+k);
function rtHost(s){
 if(s.rtHost)return s.rtHost;
 const h=s.rtHost={installed:[true,true,true,false],up:[true,true,true,true,true,true,true],downloads:{},tested:{},logs:[],agents:1};
 try{const saved=JSON.parse(s.store?.getItem('zrig-inference-23-'+s.identity)||'null');if(saved){h.installed[3]=saved.installed===true;h.tested=saved.tested||{};h.named=saved.named||{};h.custom=saved.custom||{}}}catch{}
 return h
}
function rtPersist(s){
 const h=rtHost(s);try{s.store?.setItem('zrig-inference-23-'+s.identity,JSON.stringify({installed:h.installed[3],tested:h.tested,named:h.named,custom:h.custom}))}catch{s.notice='Inference settings are temporary'}
}
function rtState(v){return v.routing??={roles:{},allowed:[],private:false,restricted:{},deny:[],paid:false,records:[],consults:[],budgets:{},attempts:{}}}
function rtBudget(v){
 const r=rtState(v),id=v.cx?.id||1;
 return r.budgets[id]??={tokens:0,cost:0,advice:0,escalations:0,limit:0,cap:0,consultLimit:2}
}
function rtProfile(v){const r=rtState(v);return r.taskProfile?.id===(v.cx?.id||1)?r.taskProfile.name:rtPref(v,'profile')}
const rtClients=s=>current(s).rtClients||rtHost(s).agents;
const rtSite=id=>rtSites[options[id].p];
function rtUnavailable(s,id){
 const h=rtHost(s),p=options[id].p;
 return id>=6&&!h.installed[id-6]?'Not installed':!h.up[p]?'Offline':s.limited===p?'Limit reached':''
}
function rtOrder(s,role,profile){
 const v=current(s),r=rtState(v),main=choice(s),small=['Naming','Classifier','Formatting','Memory'].includes(role),assist=['Explorer','Retriever','Summariser','Explanation','Commit','Tester'].includes(role);
 if(profile==='Custom'&&!Object.keys(r.roles).length&&rtHost(s).custom)r.roles=cxCopy(rtHost(s).custom);
 let a=profile==='Single model'?[main]:profile==='Custom'?(r.roles[role]?.order||[main]):profile==='Offline'?[7,9,6]:profile==='Private'?[8,7,6]:profile==='Quality'?[5,main,4,8]:small?[6,7,main]:assist?(profile==='Economy'?[7,8,1,main]:[8,7,main]):['Advisor','Reviewer','Evaluator','Planner'].includes(role)?[5,4,main,8]:profile==='Economy'?[8,1,main]:[main,4,8];
 if(r.escalated?.task===(v.cx?.id||1)&&role==='Primary')a=[r.escalated.model,...a];
 if(rtPref(v,'fallback')&&profile==='Single model')a.push(4,0,7);
 return [...new Set(a)]
}
function rtPlan(s,role='Explorer',size=12,over={}){
 const v=current(s),r=rtState(v),h=rtHost(s),profile=over.profile||rtProfile(v),b=rtBudget(v),main=choice(s);
 const data=over.data||(['Naming','Classifier','Formatting'].includes(role)?['Prompt']:['Prompt','Source','Tool output',...(v.files?.length?['Attachments']:[]),...(v.cx?.summary?['Memory']:[])]);
 const order=over.order||rtOrder(s,role,profile),grade=['Naming','Classifier','Formatting','Memory'].includes(role)?1:['Advisor','Reviewer','Evaluator','Builder','Compactor'].includes(role)?4:3;
 const rows=[...new Set([...order,6,7,8,0,4,5,1,2,3,9])].map(id=>{
  const m=options[id],p=m.p,zone=rtClasses[p],api=s.onboard?.accounts[s.onboard.active]?.billing==='API billing'&&id===choice(s)||p===1,price=api?Math.ceil(size*3+6):0;
  const cfg=profile==='Custom'?r.roles[role]:null,required=Math.max(1,size)+(cfg?.output||1);
  let reason=profile==='Offline'&&zone!=='Device'?'Device only':(profile==='Private'||r.private)&&zone==='External'?'Private data':r.deny.includes(p)?'Destination blocked':rtUnavailable(s,id);
  if(!reason&&zone==='External'&&data.some(k=>k==='Sensitive'||r.restricted[k]))reason='Restricted evidence';
  if(!reason&&cfg?.off)reason='Role disabled';
  if(!reason&&cfg?.input&&size>cfg.input)reason='Role input cap';
  if(!reason&&over.down===p)reason='Simulated outage';
  if(!reason&&required>rtCaps[id])reason='Needs '+required+'k · fits '+rtCaps[id]+'k';
  if(!reason&&rtGrades[id]<grade)reason='Below role quality';
  if(!reason&&api&&(!r.paid||(!b.limit&&!s.onboard?.sessionCap)))reason='API approval needed';
  if(!reason&&p!==options[main].p&&zone!=='Device'&&!r.allowed.includes(p))reason='Approval needed';
  if(!reason&&p===5&&rtClients(s)>rtPref(v,'parallel')*8)reason='Queue saturated';
  if(!reason&&!['Advisor','Reviewer','Primary'].includes(role)&&p!==options[main].p&&s.quota[p]?.some(w=>w.left<=rtPref(v,'quota')))reason='Allowance reserved';
  if(!reason&&s.onboard?.sessionCap&&Object.values(r.budgets).reduce((n,x)=>n+x.cost,0)+price>s.onboard.sessionCap)reason='Session budget exceeded';
  if(!reason&&((b.limit&&b.cost+price>b.limit)||(b.cap&&b.tokens+required>b.cap)))reason='Budget exceeded';
  if(!reason&&!order.includes(id))reason='Outside assignment';
  return {id,reason,price,zone}
 });
 const pick=rows.find(x=>!x.reason);
 for(const row of rows)if(!row.reason)row.reason=pick===row?'Selected':'Standby';
 return {rows,pick,profile,size,role,data,task:v.cx?.id||1,at:Date.now(),source:r.taskProfile?.id===(v.cx?.id||1)?'task':prefSource(v,'routing.profile')}
}
function rtRecord(s,plan){
 const v=current(s),r=rtState(v),b=rtBudget(v),h=rtHost(s);
 r.records.unshift(plan);r.records.length=Math.min(80,r.records.length);
 if(plan.pick){lcMeter(v,rtModels[plan.pick.id],plan.role,plan.size*1000,null,plan.pick.price,'route');b.tokens+=plan.size+1;b.cost+=plan.pick.price}
 h.logs.unshift({role:plan.role,model:plan.pick?rtModels[plan.pick.id]:'Paused',task:plan.task,profile:plan.profile,inputK:plan.size,apiCents:plan.pick?.price||0,location:plan.pick?.zone||'Blocked',provider:plan.pick?rtSite(plan.pick.id):'None',at:plan.at});
 h.logs.length=Math.min(400,h.logs.length)
}
function rtStart(s,v,q,files){
 const r=rtState(v),b=rtBudget(v),profile=rtProfile(v);
 if(s.onboard?.expired||s.onboard?.broken||!s.provider){setDraft(v,q);v.files=files;obOpen(s,s.onboard?.broken?'doctor':'login');return false}
 if(s.onboard?.needsBudget||(s.onboard?.accounts[s.onboard.active]?.billing==='API billing'&&!s.onboard.sessionCap&&!b.limit)){setDraft(v,q);v.files=files;obPanel(s,'billing',{id:s.onboard.accounts[s.onboard.active].provider,source:'Saved reference',scope:0});return false}
 if(profile==='Single model'&&!r.private&&!Object.values(r.restricted).some(Boolean)&&!r.deny.length&&!b.limit&&!b.cap&&!r.escalated&&!r.once&&choice(s)<6&&!rtUnavailable(s,choice(s))){
  const size=Math.max(1,Math.ceil((v.pct||0)+(q.length/4+attachmentTokens(files))/1000));
  if(options[choice(s)].p!==1){const a=rtPlan(s,'Primary',size);if(a.pick){rtRecord(s,a);return true}}
 }
 const size=Math.max(1,Math.ceil((v.pct||0)+(q.length/4+attachmentTokens(files))/1000));
 const plan=rtPlan(s,'Primary',size,{order:r.once?[r.once.id]:undefined,data:['Prompt','Source','Tool output','Memory',...(files.length?['Attachments']:[])]});
 rtRecord(s,plan);
 if(!plan.pick){setDraft(v,q);v.files=files;rtPanel(s,'decision',{plan,msg:'Paused · Draft retained. Review permissions or budget.'});return false}
 delete r.once;v.rtRun=plan;return true
}
function rtConsult(s,role,q='',auto=false){
 const v=current(s),r=rtState(v),b=rtBudget(v);
 if(role==='Advisor'&&auto&&b.advice>=b.consultLimit)return;
 const plan=rtPlan(s,role,Math.max(1,Math.ceil(q.length/4000)+2));
 if(!plan.pick){if(!auto)rtPanel(s,'decision',{plan,msg:'No eligible destination · P Providers   B Budget'});return}
 const card={plan,role,q:q||(role==='Advisor'?'How should we verify CSV escaping?':'CSV fields round-trip without changing column order'),evidence:(!v.fresh||v.taskAt<v.turns.length)&&v.turns.at(-1)?.[1]||'No prior evidence supplied',ticks:12,auto};
 r.consults.unshift(card);if(role==='Advisor')b.advice++;
 if(!auto)rtPanel(s,'consult',{card});return card
}
function rtTick(s){
 const h=s.rtHost;
 if(h)for(const [id,d] of Object.entries(h.downloads)){
  if(d.pause)continue;
  if(++d.t>=32){if(d.test)h.tested[id]=true;else h.installed[id-6]=true;delete h.downloads[id];rtPersist(s)}
 }
 const previous=s.active;
 for(const v of s.list){
 const r=v.routing;if(!r?.consults.some(a=>a.ticks))continue;s.active=v.id;
 for(const a of r?.consults||[])if(a.ticks>0&&!--a.ticks){
  const check=rtPlan(s,a.role,a.plan.size,{order:[a.plan.pick.id],data:a.plan.data});
  if(a.q.length===0||check.task!==a.plan.task||!check.pick){a.cancelled=true;continue}
  rtRecord(s,a.plan);a.answer=a.role==='Evaluator'?'Needs evidence · Run a round-trip test with commas, quotes and newlines. A model verdict cannot prove correctness.':'Use a CSV writer and test round trips. Compare column order with JSON. Check quotes, commas and embedded newlines.';
  if(v.id===previous)s.notice='◈ '+a.role+' ready · F4 A'
 }
 }s.active=previous
}
const rtBusy=s=>s.rtHost&&Object.values(s.rtHost.downloads).some(d=>!d.pause)||s.list.some(v=>v.routing?.consults.some(a=>a.ticks>0));
function rtPanel(s,page,data={}){s.overlay='routing';s.mode='chat';s.rp={page,i:0,...data}}
function rtOpen(s,k,q=''){
 if(k==='routingbudget')k='budget';if(k==='modelescalate')k='escalate';
 const v=current(s),r=rtState(v);rtHost(s);
 if(k==='local'&&q)k=q==='status'?'capacity':'catalogue';
 if(k==='routing'&&q)k='test';
 if(k==='advise'||k==='evaluate'){rtConsult(s,k==='advise'?'Advisor':'Evaluator',q);return}
 if(k==='profile'&&q){const profile=rtProfiles.find(x=>x.toLowerCase().startsWith(q.toLowerCase()));if(profile){rtPanel(s,'preview',{profile,scope:0});return}}
 if(k==='escalate'){rtPanel(s,'escalate',{i:5});return}
 rtPanel(s,k,{i:k==='catalogue'?3:0})
}
const rtScopes=['Session','Task','Agent + repo','Repository','User'];
function rtView(s){
 const v=current(s),r=rtState(v),h=rtHost(s),p=s.rp,b=rtBudget(v),profile=rtProfile(v);
 const name=id=>rtModels[id],modelRows=()=>options.map(m=>[m.name,rtUnavailable(s,m.id)||rtSite(m.id)+' · '+rtCaps[m.id]+'k']);
 const roleRow=(role,pr)=>{const cfg=(p.roles||r.roles)[role],ids=pr==='Custom'&&cfg?cfg.order:rtOrder(s,role,pr);return [role,cfg?.off&&pr==='Custom'?'Disabled':name(ids[0])+' · '+rtSite(ids[0])]};
 let title=rtCommands[p.page]||p.page,sub=profile,rows=[],foot='',note='',body=[];
 const id=p.id??6,d=h.downloads[id],hw=rtHardware[id-6],site=p.site??0;
 switch(p.page){
 case 'routing':
  title='F7  Routing';sub=profile+' · '+prefSource(v,'routing.profile');rows=rtRoles.map(role=>roleRow(role,profile));note='Assignments · requirements and data policy checked at dispatch';foot='Enter Edit   P Profile   T Test   H History   S Settings';break;
 case 'profile':
  rows=rtProfiles.map((x,i)=>[x,['Selected primary','Offload supporting work','Prefer lower cost','Strongest eligible first','Device + approved private','This device only','Explicit assignments'][i]]);
  note='Current · '+profile;foot='Enter Preview   N Save named   I Recall   X Export';break;
 case 'preview':
  title='Review assignments';sub=profile+' → '+p.profile;rows=rtRoles.map(role=>roleRow(role,p.profile));note='Scope · '+rtScopes[p.scope]+' · Active steps keep their model';foot='← → Scope   Enter Apply   Esc Cancel';break;
 case 'named':title='Saved profiles';rows=Object.entries(h.named||{}).map(([n,a])=>[n,a.profile]);foot='Enter Preview   D Remove';break;
 case 'name':title='Save profile';body=['Name for these role assignments','',p.text+'▏','Credentials and destination approvals are excluded.'];foot='Enter Save   Esc Cancel';break;
 case 'assign':
 case 'escalate':
 case 'once':
  title=p.role||({escalate:'Escalate current task',once:'One prompt only'})[p.page];rows=modelRows();note=p.role?'Enter changes Custom · F appends fallback · O toggle role':'Review data destination before applying';foot=p.role?'Enter Assign   F Fallback   O Toggle   B Budgets':'Enter Review   Esc Cancel';break;
 case 'role':
  title=p.role+' · Limits';rows=['Effort','Context budget','Output budget','Fallback chain'].map((n,i)=>[n,[p.cfg.effort||'Inherit',(p.cfg.input||64)+'k',(p.cfg.output||4)+'k',(p.cfg.order||[]).map(name).join(' → ')||'Inherit'][i]]);foot='← → Adjust   Enter Save';break;
 case 'providers':
  title='F7  Providers';sub='Simulated endpoints';
  rows=rtSites.map((n,i)=>[n,!h.up[i]?'Offline':i===5?'Private · '+rtClients(s)+' clients':i===1?r.paid?'API enabled':'API locked':i<3?(s.quota[i]?.[0].left??0)+'% · Subscription':rtClasses[i]+' · Ready']);
  rows.push(['Computer','Private · Sleeping']);note=r.private?'Private repository · External routes blocked':'Select an endpoint to inspect availability and access';foot='Enter Inspect   P Private   D Policy   A Accounts   Q Queue';break;
 case 'data':
  title='External data policy';sub='Current session';rows=rtData.map(x=>[x,x==='Sensitive'||r.restricted[x]?'Blocked':'Subject to route']);
  note='Demo labels only · summaries retain restrictions';foot='Enter Toggle restriction   Esc Back';break;
 case 'endpoint':
  title=rtSites[site];sub=rtClasses[site]+' · '+(h.up[site]?'Ready':'Offline');
  body=['Models      '+options.filter(m=>m.p===site).map(m=>m.name).join(', '),'Runtime     '+['Subscription','Metered API','Subscription','System model','MLX','vLLM · private network','llama.cpp'][site],'Connection  '+(h.up[site]?'Simulated · authenticated':'Unavailable'),'Latency     '+[160,210,190,3,4,18,5][site]+' ms · fixture','Access      '+(r.deny.includes(site)?'Blocked':site===1&&!r.paid?'Requires API approval':r.allowed.includes(site)||site>=3&&site!==5?'Approved':'Primary or approval only'),'Concurrency '+(site===5?rtPref(v,'parallel'):2)+' requests'];
  foot='T Test   O Online/offline   A Authorise   D Block   S Settings';break;
 case 'allow':
  title='Approve destination?';sub=rtSites[site];body=['Scope       Current session','May include prompt, selected evidence, code and tool output.','No grants or credentials accompany a consultation.',site===1?'Metered API · simulated charges apply. Set a budget first.':'Routing still respects the active privacy profile.','','Only this offline prototype changes.'];foot='Y Authorise   Esc Cancel';break;
 case 'local':
  title='F7  Local inference';sub='Desktop · M3 Max · 36 GB';rows=[['Apple AFM','On device · 8k'],['Qwen 8B','MLX · 7 GB'],['Coder 7B',h.installed[3]?'llama.cpp · installed':'Available · 4 GB'],['Atlas · Qwen 32B',h.up[5]?'Private · 26 GB':'Offline'],['Shared inference','Capacity and queues'],['Model catalogue','Browse compatible weights']];
  note=rtPref(v,'power')+' · '+rtPref(v,'reserve')+' GB reserved · Sample hardware';foot='Enter Inspect   I Install   B Benchmark   Q Capacity';break;
 case 'catalogue':
 case 'benchmark':
  title=p.page==='benchmark'?'Benchmark models':'Model catalogue';rows=rtHardware.map((x,i)=>[x[0],p.page==='benchmark'?h.tested[i+6]?'Evaluated · sample':'Run suitability test':h.installed[i]?'Available · '+x[2]:x[1]+' · '+x[2]+' RAM']);foot='Enter Inspect   Esc Back';note='Illustrative sizes and workload scores · no network use';break;
 case 'model':
  title=hw[0];sub=hw[5]+' · '+rtSite(id);
  body=['Download    '+hw[1]+'    Runtime memory    '+hw[2],'Context     '+hw[3]+' advertised · '+rtCaps[id]+'k demo limit','Revision    r1 · '+(id===6?'System':'Q4 · pinned')+' · '+hw[4],'Suitability '+(id===6?'Small classification tasks':id===8?'Atlas only · shared GPU':'Comfortable on Desktop'),'Integrity   Simulated check · custom code disabled',d?(d.test?'Evaluating ':'Installing ')+Math.round(d.t/32*100)+'% '+(d.pause?'Paused':''):(h.installed[id-6]?'Installed':'Ready for installation')];
  foot=d?'Space Pause / resume   X Cancel   Esc Background':'I Install   B Benchmark   R Results   D Remove   Enter Select';break;
 case 'remove':title='Remove model?';body=[hw[0]+' · '+hw[1],'Only the managed workshop copy will be removed.'];foot='Y Remove   Esc Cancel';break;
 case 'scores':title='Evaluation · '+hw[0];sub='Simulated · r1';rows=['Code edits','Instruction following','Structured output','Retrieval','Summarisation','Throughput'].map((n,i)=>[n,[['Limited','Good','Excellent','Fair'][id-6],'Good','Pass',rtCaps[id]+'k effective','Good',[48,39,56,32][id-6]+' tokens/s'][i]]);foot='B Run again   Esc Back';break;
 case 'capacity':{
  const slots=Math.min(rtClients(s),rtPref(v,'parallel'));title='Shared inference';sub=h.up[5]?'Atlas · Private':'Atlas · Offline';
  rows=[['Desktop · MLX',rtPref(v,'power')+' · 7 GB'],['Atlas · Qwen 32B','26 GB · shared weights'],['Agent clients',String(rtClients(s))],['Running',String(h.up[5]?slots:0)],['Waiting',String(h.up[5]?rtClients(s)-slots:rtClients(s))],['Scheduling','Interactive first · fair queue']];
  note='Separate request contexts · shared model weights';foot='← → Clients   O Atlas online/offline   S Settings';break}
 case 'budget':
  title='Task budget';sub='Task '+(v.cx?.id||1)+' · simulated';
  rows=[['API spending','$'+(b.cost/100).toFixed(2)+' / '+(b.limit?'$'+b.limit/100:'No cap')],['Total tokens',b.tokens+'k / '+(b.cap?b.cap+'k':'No cap')],['Automatic consultations',b.advice+' / '+b.consultLimit],['Escalations',b.escalations+' / 1'],['Automatic advice',rtPref(v,'automatic')?'On':'Off'],['Independent evaluation',rtPref(v,'evaluate')?'On':'Off'],['Auto escalation',rtPref(v,'escalate')?'On':'Off']];
  note=b.limit&&b.cost>=b.limit*.8||b.cap&&b.tokens>=b.cap*.8?'Budget warning · 80% or more consumed':'Per task · warnings at 80% · API access requires approval';foot='← → Adjust   Enter Toggle   S Settings   Esc Back';break;
 case 'test':{
  const a=rtPlan(s,p.role||'Explorer',p.size||12,{down:p.down});rows=a.rows.map(x=>[name(x.id),x.reason]);title='Routing test';sub=a.role+' · '+a.size+'k input';note=profile+' · Atlas '+(p.down===5?'simulated offline':h.up[5]?'online':'offline')+' · No model call';foot='← → Size   R Role   O Outage   Enter Details   P Providers';break}
 case 'decision':{
  const a=p.plan;title='Routing decision';sub=a.role+' · '+a.size+'k · '+a.source;rows=a.rows.map(x=>[name(x.id),x.reason]);note=a.pick?rtSite(a.pick.id)+' · '+a.pick.zone+' · $'+(a.pick.price/100).toFixed(2)+' simulated API':'No eligible model · check destination, context or budget';foot=p.apply?'Y Confirm   P Providers   B Budget   Esc Cancel':'Enter Inspect   P Providers   B Budget   T Test   Esc Back';break}
 case 'explain':{
  const a=p.plan,x=a.rows[p.row],m=options[x.id];title=m.name;sub=x.reason;
  body=['Workload    '+a.role+' · '+a.profile,'Destination '+rtSite(x.id)+' · '+x.zone,'Input       '+a.size+'k · effective window '+rtCaps[x.id]+'k','Data        '+a.data.join(', '),'Source      '+a.source+' · task '+a.task,'Estimate    $'+(x.price/100).toFixed(2)+' API · '+[160,210,190,3,4,18,5][m.p]+' ms latency'];
  foot='Esc Back';break}
 case 'consult':{
  const a=p.card;title='◈ '+a.role;sub=name(a.plan.pick.id)+' · '+(a.cancelled?'Cancelled':a.ticks?'Running':'Complete');
  body=['Question · '+a.q,'Evidence · '+a.evidence,'Read only · '+(a.auto?(a.role==='Evaluator'?'Completion check':'Repeated failures'):'Explicit request')+' · '+rtSite(a.plan.pick.id),a.cancelled?'No recommendation.':a.ticks?'Consulting '+name(a.plan.pick.id)+'…':a.answer];
  foot=a.ticks?'X Cancel   Esc Background':'D Decision   F Follow-up   Esc Back';break}
 case 'consults':title='F4  Consultations';rows=r.consults.map(a=>['◈ '+a.role+' · '+name(a.plan.pick.id),a.cancelled?'Cancelled':a.ticks?'Running':'Complete']);foot='Enter Inspect   A Ask   E Evaluate';break;
 case 'follow':title='Follow-up question';body=[p.text+'▏'];foot='Enter Ask   Esc Cancel';break;
 case 'history':title='Routing history';rows=r.records.map(a=>[a.role+' · '+a.size+'k',a.pick?name(a.pick.id):'Paused']);foot='Enter Decision   T Test   Esc Back';break;
 case 'usage':{
  const field=['model','role','location','task','provider'][p.group||0],sum={};title='F6  Routing usage';sub='By '+field+' · simulated';
  for(const a of h.logs){const t=sum[a[field]]??={k:0,c:0};t.k+=a.model==='Paused'?0:a.inputK+1;t.c+=a.apiCents}
  rows=Object.entries(sum).map(([n,t])=>[n,t.k+'k · $'+(t.c/100).toFixed(2)+' API']);note='Routed requests this run · subscriptions excluded from spend';foot='← → Group   H Decisions   J JSON   C CSV   B Budget';break}
 }
 return {title,sub,rows,body,foot,note}
}
function rtDraw(s,{frame,line,put,end,clip}){
 const p=s.rp,{title,sub,rows,body,foot,note}=rtView(s);
 frame(clip(title,30),clip(sub,31),['allow','remove'].includes(p.page)?amber:['consult','consults'].includes(p.page)?purple:sky);
 const top=Math.max(0,Math.min(p.i-3,rows.length-7));
 if(rows.length>7)end(6,(p.i+1)+' / '+rows.length,dim);
 rows.slice(top,top+7).forEach(([label,value],j)=>{
  const y=7+j,on=top+j===p.i,id='rt:'+String(top+j);
  line(y,on,id);put(7,y,clip(label,29),on?sky:fg,on,null,id);
  end(y,clip(value,34),value==='Selected'||value==='Ready'?mint:/offline|blocked|paused|exceeded/i.test(value)?amber:on?sky:dim,id)
 });
 const lines=body.flatMap(x=>String(x).split('\n').flatMap(t=>t.match(/.{1,65}(?:\s|$)|.{1,65}/g)||['']));
 if(!rows.length&&!lines.length)put(6,9,'No entries yet.',dim);
 p.max=Math.max(0,rows.length-1,lines.length-7);
 if(lines.length>7)end(6,'↑↓ '+(p.i+1)+' / '+(p.max+1),dim);
 lines.slice(p.i,p.i+7).forEach((t,i)=>put(5,7+i,clip(t,65),i===0?sky:fg,i===0));
 put(5,14,clip(note,65),dim);put(5,15,clip(p.msg||'',65),amber);put(5,16,clip(foot,66),mint,1)
}
function rtKey(s,key){
 const p=s.rp,v=current(s),h=rtHost(s),r=rtState(v),b=rtBudget(v),page=p.page,k=key.toLowerCase(),i=p.i,site=p.site,id=p.id;
 const push=(page,data={})=>rtPanel(s,page,{back:p,...data}),back=()=>{if(p.back)s.rp=p.back;else{s.overlay=p.from||'';if(p.from==='usage')s.sub=''}};
 const ok=k==='enter',d=k==='arrowright'?1:k==='arrowleft'?-1:0,cycle=(a,x,n=1)=>a[(a.indexOf(x)+a.length+n)%a.length];
 if(k==='escape'){back();return}
 p.msg='';
 if(['name','follow'].includes(page)){
  if(ok&&p.text.trim()){
   if(page==='name'){if(!/^[A-Za-z0-9][A-Za-z0-9 _-]*$/.test(p.text)){p.msg='Use letters, digits, spaces or dashes.';return}(h.named??={})[p.text]={profile:rtProfile(v),roles:cxCopy(r.roles)};rtPersist(s);back()}
   else rtConsult(s,'Advisor',p.text+' · Prior question: '+p.card.q.slice(0,60));return
  }
  if(k==='backspace')p.text=p.text.slice(0,-1);else if(key.length===1&&key>=' ')p.text=(p.text+key).slice(0,page==='name'?24:220);return
 }
 if(k.startsWith('rt:')){p.i=+key.slice(3);return}
 if(['arrowup','arrowdown','home','end'].includes(k)){p.i=k==='home'?0:k==='end'?p.max:Math.max(0,Math.min(p.max,i+(k==='arrowdown'?1:-1)));return}
 if(k==='s'&&['routing','capacity','endpoint','budget'].includes(page)){openSettings(s,'routing');return}
 function exportData(file,obj){try{prefsIO(s).export('zrig-'+file+'-'+Date.now()+(typeof obj==='string'?'.csv':'.json'),typeof obj==='string'?obj:JSON.stringify(obj,null,2));p.msg='Exported · '+file}catch{p.msg='Export unavailable'}}
 switch(page){
 case 'routing':
  if(k==='p')push('profile');if(k==='h')push('history');if(k==='t')push('test',{role:rtRoles[i]});if(k==='1')push('once');if(ok)push('assign',{role:rtRoles[i]});break;
 case 'profile':
  if(ok)push('preview',{profile:rtProfiles[i],scope:0});
  if(k==='n')push('name',{text:''});if(k==='i')push('named');if(k==='x')exportData('profile',{profile:rtProfile(v),roles:r.roles});break;
 case 'named':{
  const n=Object.keys(h.named||{})[i];if(!n)return;
  if(ok)push('preview',{...h.named[n],scope:0});
  if(k==='d'){delete h.named[n];p.i=0;rtPersist(s)}break}
 case 'preview':
  if(d)p.scope=(p.scope+5+d)%5;
  if(ok){
   if(p.scope===1)r.taskProfile={id:v.cx?.id||1,name:p.profile};
   else{if(!quickPref(s,'routing.profile',p.profile,['session','','agent','repo','user'][p.scope])){p.msg=s.notice;return}delete r.taskProfile}
   if(p.roles)r.roles=cxCopy(p.roles);
   if(p.profile==='Custom'&&p.scope>=2){h.custom=cxCopy(r.roles);rtPersist(s)}
   rtPanel(s,'routing',{msg:'Profile applied · '+rtScopes[p.scope]})
  }break;
 case 'assign':{
  const cfg=cxCopy(r.roles[p.role]||{order:[choice(s)]});
  if(k==='b'){push('role',{role:p.role,cfg});return}
  if(!ok&&!['f','o'].includes(k))return;
  if(ok){cfg.order=[i];cfg.off=false}else if(k==='f')cfg.order=[...new Set([...cfg.order,i])];else if(p.role!=='Primary')cfg.off=!cfg.off;
  push('preview',{profile:'Custom',scope:0,roles:{...r.roles,[p.role]:cfg}});break}
 case 'role':
  if(d){if(!i)p.cfg.effort=cycle(['Inherit','Low','Medium','High'],p.cfg.effort||'Inherit',d);
   if(i===1)p.cfg.input=cycle([4,8,16,32,64,128],p.cfg.input||64,d);
   if(i===2)p.cfg.output=cycle([1,2,4,8,16],p.cfg.output||4,d)}
  if(ok)push('preview',{profile:'Custom',scope:0,roles:{...r.roles,[p.role]:p.cfg}});break;
 case 'escalate':case 'once':
  if(ok)push('decision',{plan:rtPlan(s,'Primary',Math.ceil(v.pct||1),{order:[i]}),apply:page});break;
 case 'providers':
  if(k==='a'){obOpen(s,'accounts');return}if(k==='d')push('data');if(k==='l')push('local');if(k==='q')push('capacity');if(k==='p')r.private=!r.private;
  if(ok){if(i===7){p.msg='Computer · sleeping · no inference service';return}push('endpoint',{site:i})}break;
 case 'data':if(ok&&i<5)r.restricted[rtData[i]]=!r.restricted[rtData[i]];break;
 case 'endpoint':
  if(k==='t')p.msg=h.up[site]?'Simulation passed · endpoint ready':'No response · simulated outage';
  if(k==='o')h.up[site]=!h.up[site];
  if(k==='d'){r.deny.push(site);r.allowed=r.allowed.filter(x=>x!==site);if(site===1)r.paid=false}
  if(k==='a')push('allow',{site});break;
 case 'allow':
  if(k==='y'){
   if(site===1&&!b.limit){p.msg='Set a metered spending cap with /budget first.';return}
   r.deny=r.deny.filter(x=>x!==site);r.allowed.push(site);if(site===1)r.paid=true;back()
  }break;
 case 'local':
  if(k==='q'||ok&&i===4)push('capacity');else if(k==='i'||ok&&i===5)push('catalogue',{i:3});else if(k==='b')push('benchmark');else if(ok)push('model',{id:[6,7,9,8][i]});break;
 case 'catalogue':case 'benchmark':if(ok)push('model',{id:6+i});break;
 case 'model':case 'scores':{
  const job=h.downloads[id];
  if(job){if(k===' '||k==='space')job.pause=!job.pause;if(k==='x')delete h.downloads[id];return}
  if(k==='i'&&id===9&&!h.installed[3])h.downloads[id]={t:0};
  if(k==='d'&&id===9&&h.installed[3])push('remove');
  if(k==='b'){if(rtUnavailable(s,id)){p.msg='Model unavailable';return}h.downloads[id]={test:true,t:0};if(page==='scores')back()}
  if(k==='r'){if(!h.tested[id])p.msg='Run benchmark with B first.';else push('scores',{id})}
  if(ok&&!s.provider&&id===9&&h.installed[3]){obPanel(s,'localConfirm',{model:9});return}
  if(ok){if(rtUnavailable(s,id)){p.msg='Install or connect this model first.';return}begin(s);selectKey(s,'model:'+id)}
  break}
 case 'remove':if(k==='y'){if(choice(s)===id){p.msg='Choose another primary first.';return}h.installed[3]=false;delete h.tested[id];rtPersist(s);back()}break;
 case 'capacity':if(d)v.rtClients=cycle([1,4,12,24,60],rtClients(s),d);if(k==='o')h.up[5]=!h.up[5];break;
 case 'budget':
  if(d||ok){
   if(i===0)b.limit=Math.max(0,b.limit+(d||1)*100);
   if(i===1)b.cap=Math.max(0,b.cap+(d||1)*10);
   if(i===2)b.consultLimit=Math.max(0,b.consultLimit+(d||1));
   if(i>=4){const key=['automatic','evaluate','escalate'][i-4];quickPref(s,'routing.'+key,!rtPref(v,key))}
  }break;
 case 'test':
  if(k==='p')push('providers');if(k==='o')p.down=p.down===5?null:5;
  if(k==='r')p.role=cycle(rtRoles,p.role||'Explorer');
  if(d)p.size=cycle([2,6,12,24,48,80,160,220],p.size||12,d);
  if(ok)push('decision',{plan:rtPlan(s,p.role||'Explorer',p.size||12,{down:p.down})});break;
 case 'decision':
  if(ok)push('explain',{plan:p.plan,row:i});if(k==='b')push('budget');if(k==='p')push('providers');if(k==='t')push('test');
  if(k==='y'&&p.apply&&p.plan.pick){
   const model=p.plan.pick.id;if(p.apply==='escalate'&&rtGrades[model]<=rtGrades[choice(s)]){p.msg='Choose a stronger model for escalation.';return}if(!rtPlan(s,'Primary',p.plan.size,{order:[model]}).pick){p.msg='Route changed · Review again';return}
   if(p.apply==='once')r.once={id:model};
   else{if(b.escalations){p.msg='Task escalation limit reached';return}b.escalations++;r.escalated={model,task:v.cx?.id||1}}
   s.overlay='';s.notice=rtModels[model]+' · next safe step'
  }break;
 case 'consult':
  if(k==='x'&&p.card.ticks){p.card.ticks=0;p.card.cancelled=true}
  if(k==='d')push('decision',{plan:p.card.plan});
  if(k==='f'&&!p.card.ticks)push('follow',{text:'',card:p.card});break;
 case 'consults':
  if(ok&&r.consults[i])push('consult',{card:r.consults[i]});
  if(k==='a'||k==='e')rtOpen(s,k==='a'?'advise':'evaluate');break;
 case 'history':if(ok&&r.records[i])push('decision',{plan:r.records[i]});if(k==='t')push('test');break;
 case 'usage':
  if(d)p.group=((p.group||0)+5+d)%5;
  if(k==='h')push('history');if(k==='b')push('budget');
  if(k==='j')exportData('usage',h.logs);
  if(k==='c')exportData('usage',['role,model,task,profile,inputK,apiCents,location,provider,at',...h.logs.map(a=>Object.values(a).join(','))].join('\n'));break
 }
}
function rtFailure(s){
 const v=current(s),r=rtState(v),b=rtBudget(v),key=(v.cx?.id||1)+'-csv';
 const count=r.attempts[key]=(r.attempts[key]||0)+1;
 if(count===3&&rtPref(v,'automatic'))rtConsult(s,'Advisor','Three CSV tests failed. What evidence should we check?',true);
 if(count>=4&&rtPref(v,'escalate')&&!b.escalations){
  const a=rtPlan(s,'Advisor',Math.ceil(v.pct||1),{order:[5,4,8]});
  if(a.pick&&rtGrades[a.pick.id]>rtGrades[choice(s)]){r.escalated={model:a.pick.id,task:v.cx?.id||1};b.escalations++;s.notice='Escalated · '+rtModels[a.pick.id]}
 }
}
function rtDemo(s,k){
 const v=current(s),r=rtState(v),h=rtHost(s);
 if(k==='local'||k==='bench'||k==='install'||k==='spark'||k==='queue'){
  if(k==='queue')v.rtClients=60;
  rtPanel(s,({local:'local',bench:'benchmark',install:'model',spark:'endpoint',queue:'capacity'})[k],{site:5,id:9});return
 }
 if(k==='balanced'){rtOpen(s,'profile','balanced');return}
 v.title='CSV export regression';v.turns=[['Review the CSV tests','Quoted names shift the final column.']];v.status='Saved';v.pct=12;
 r.allowed=[2,5];quickPref(s,'routing.profile','Balanced');
 if(k==='advisor'){rtOpen(s,'advise');return}
 if(k==='retry'){quickPref(s,'routing.automatic',true);for(let i=0;i<3;i++)rtFailure(s);rtPanel(s,'consult',{card:r.consults[0]});return}
 if(k==='private'){r.private=true;rtPanel(s,'decision',{plan:rtPlan(s,'Advisor',12,{order:[5]}),msg:'Private repository · External consultation blocked'});return}
 if(k==='budget'){rtBudget(v).cap=10;rtBudget(v).tokens=10}
 if(k==='usage'){for(const role of ['Primary','Explorer','Classifier','Reviewer'])rtRecord(s,rtPlan(s,role,role==='Classifier'?1:12));rtPanel(s,'usage');return}
 const plan=rtPlan(s,k==='limit'?'Primary':'Explorer',k==='small'?80:12,{down:k==='offline'?5:k==='limit'?0:undefined});
 rtRecord(s,plan);rtPanel(s,'decision',{plan,msg:({limit:'Simulated subscription limit',offline:'Atlas offline · alternate route',small:'Large input · evaluate context capacity',budget:'Task paused · B to adjust budget'})[k]||'Selected evidence · 12k exploration request'})
}
