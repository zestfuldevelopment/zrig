'use strict';
const W=76,H=24;
const palette=['#101220','#e9eaf7','#a3acc6','#5de8bd','#63dafe','#ffca73','#bf9cff','#ff9398','#373e58','#182039','#142537','#13272d','#302529','#2b243e','#3e8ca6','#ffc08e','#7166ae','#49467e','#b289d3','#f58693','#513915','#572531','#382957','#ffc59a','#ff937f','#fa738c','#d46494','#925d98','#604c8d','#37345e','#242645','#1a1d34','#373e6b','#263155','#18243f','#72e3c9','#81bcff','#a594fd','#d18cdb'];
const base=0,fg=1,dim=2,mint=3,sky=4,amber=5,purple=6,red=7,rule=8,navy=9,sea=10,pine=11,wine=12,plum=13;
const night=palette.push('#090e1a')-1,cursorBG=palette.push('#153447')-1,muted=palette.push('#77819e')-1;
const desired=s=>s.scope===3?s.global:s.target;
const tooLong=(s,id)=>(current(s).pct||0)>options[id].cap;
const spinner='⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏',blocks='▁▂▃▄▅▆▇█';
const defaultRoot='~/dev/zrig';
function records(){
 return [
 ['Linux release','Running','now','main','1.42',32,'Also check the ARM build.',[
 ['Build zrig for Linux.','The release build is running.'],
 ['Check the install path too.','I’ll check the binary after linking.']]],
 ['Replay after reconnect','Saved','8m','fix/replay','0.84',27,'Check the iPhone build too.',[
 ['Find the duplicate after reconnect.','The host replays event 42.'],
 ['Where should we filter it?','I recommend filtering on the client.'],
 ['Apply the client fix.','All 24 replay tests passed.']]],
 ['Windows installer','Running','now','install','2.01',41,'',[
 ['Test a clean Windows install.','The installer copied the binaries.'],
 ['Verify the PATH update.','I’m checking a fresh terminal.']]],
 ['Reconnect on mobile','Saved','1h','mobile','0.53',22,'',[
 ['Compare iPhone and Mac traces.','The Mac filters duplicate events.'],
 ['Check the mobile cursor.','The phone saves the older cursor.']]],
 ['Reduce startup time','Saved','3h','main','1.10',39,'',[
 ['Measure cold startup.','Plugin discovery takes 184ms.'],
 ['Try lazy loading.','Cold startup fell to 93ms.']]],
 ['Review sandbox policy','Saved','1d','policy','0.61',19,'',[
 ['List writes outside the repo.','Only the report uses the Desktop.'],
 ['Check the approval scope.','The grant ends with the session.']]],
 ['Terminal glyphs','Saved','3d','display','1.90',46,'',[
 ['Check the fallback fonts.','There are three missing symbols.'],
 ['Test the new glyphs.','All glyphs fit their cells.']]]
 ].map(([title,status,age,ref,cost,pct,draft,turns],id)=>({root:id===6?'~/dev/zterm':defaultRoot,title,status,age,ref,cost,pct,draft,turns,id,cursor:draft.length,queue:[]}))
}
function results(s){return s.list.filter(v=>[v.title,v.ref,...v.turns.flat()].join(' ').toLowerCase().includes(s.query.trim().toLowerCase()))}
function selected(s){return results(s)[s.index]}
const labels=['Help','Switch','History','Subagents','Output','Usage','Model','More','Evidence','Execution'];
const views=['help','quick','history','workers','output','usage','model','more','proof','execution'];
const accounts=[
 ['Google','Personal','Subscription'],
 ['OpenAI','Work','API billing'],
 ['Anthropic','Personal','Subscription'],['Apple','Desktop','Device'],['MLX','Desktop','Device'],['vLLM','Atlas','Private'],['llama.cpp','Desktop','Device']
];
const options=[
 ['Gemini Pro',0,200],['Gemini Flash',0,100],
 ['GPT-6.1 Terra',1,200],['GPT-6.1 Sol',1,100],
 ['Claude Sonnet',2,200],['Claude Opus',2,100],['Apple AFM',3,8],['Qwen 8B',4,32],['Qwen 32B',5,64],['Coder 7B',6,16]
].map(([name,p,cap],id)=>({id,name,p,cap}));
const scopes=['This session','This repository','Global default'];
const current=s=>s.list.find(v=>v.id===s.active);
// The simulated checkout root is stable across branch changes, forks and session renames.
function repository(s,v=current(s)){
 if(!s.repositories.has(v.root))s.repositories.set(v.root,{inputs:[],model:null,saving:true});
 const repo=s.repositories.get(v.root);
 if(s.store&&!s.seeding&&!repo.storageKey){
  repo.storageKey='zrig-workshop-v1-'+s.identity+'-'+encodeURIComponent(v.root);
  try{
   const saved=readRecall(s.store,repo.storageKey);
   repo.saving=saved.enabled;
   repo.inputs=repo.inputs.filter(e=>!saved.noSamples&&!saved.hidden.includes(e.sample));
   if(saved.enabled)for(const item of saved.entries)repo.inputs.push(item)
  }catch{storageFailure(s,repo)}
 }
 return repo
}
const choice=s=>current(s).temporary??mainModel(s,current(s));
const origin=s=>current(s).temporary!=null?'Fallback':current(s).override!=null?'Session':({agent:'Agent + repo',repo:'Repository',cli:'Command line'})[prefSource(current(s),'models.model')]||'Global';
const locked=(s,id)=>!!rtUnavailable(s,id);
const stopped=s=>locked(s,choice(s));
const matches=s=>options.filter(m=>s.filter.trim().toLowerCase().split(/ +/).every(w=>[m.name,...accounts[m.p]].join(' ').toLowerCase().includes(w)));
const profiles=[
 ['High',['Low','Medium','High'],'Tools · Images · PDF · Structured output'],
 ['Low',['Low','High'],'Tools · Images · Structured output'],
 ['Medium',['Low','Medium','High','Max'],'Tools · Images · Structured output'],
 ['High',['Medium','High','Max'],'Tools · Images · Structured output'],
 ['Medium',['Low','Medium','High'],'Tools · Images · PDF'],
 ['High',['Low','Medium','High','Max'],'Tools · Images · PDF']
];
for(let i=6;i<10;i++)profiles.push(['Low',['Low'],i===6?'Naming · Classification':'Text · Structured output']);
const effort=(s,id)=>{
 const v=current(s),value=prefValue(v,'models.effort');
 return profiles[id][1].includes(value)&&(!v.effortFor||v.effortFor===id+1)?value:s.saved[id]??profiles[id][0]
};
const pendingLevel=(s,id)=>s.pendingEffort[id]??effort(s,id);
function editEffort(s,direct){
 if(direct)begin(s);
 const id=s.target;
 s.direct=direct;s.page='effort';s.level=profiles[id][1].indexOf(pendingLevel(s,id))
}
function begin(s){
 s.pendingEffort={};s.direct=false;
 s.overlay='model';s.filter='';s.target=choice(s);s.page='list';s.scope=0;s.warn='';s.notice='';
}
function selectKey(s,k){
 const m=options[s.target],list=matches(s);
 const d=k==='ArrowDown'?1:k==='ArrowUp'?-1:0;
 if(s.page==='effort'){
  const levels=profiles[m.id][1];
  if(k==='Escape'||k==='Tab'){if(s.direct)s.overlay='';else s.page='list';return}
  if(d)s.level=(s.level+d+levels.length)%levels.length;
  if(k.startsWith('level:'))s.level=Number(k.slice(6));
  if(k==='Enter'||k==='applyEffort'){
   const val=levels[s.level];
   if(s.direct){
    if(!quickPref(s,'models.effort',val))return;current(s).effortFor=m.id+1;s.saved[m.id]=val;s.overlay='';s.notice=m.name+' · '+val+' effort'
   }else{s.pendingEffort[m.id]=val;s.page='list'}
  }
  return
 }
 if(s.page==='list'&&(k==='Tab'||k==='previewEffort')){
  if(list.length&&!locked(s,m.id))editEffort(s,false);
  return
 }
 const open=id=>{
  s.target=id;s.warn='';
  if(locked(s,id)){return}
  s.page='scope';s.scope=0
 };
 function apply(){
  const id=desired(s);
  if(prefLocked(current(s),'models.model')){s.overlay='';s.notice='Model set on command line';return}
  if(locked(s,id))return;
  if(tooLong(s,id)&&s.page!=='confirming'){s.page='overflow';s.path=0;return}
  let v=current(s);
  const fresh=s.page==='confirming'&&s.path===1,compact=s.page==='confirming'&&!fresh;
  if(fresh){
   const prior=choice(s);
   v.override=prior;s.prev=v.id;
   const empty={id:Math.max(6,...s.list.map(x=>x.id))+1,title:'New conversation',root:v.root,status:'New',age:'now',ref:v.ref,cost:'0.00',pct:0,draft:'',turns:[],cursor:0,queue:[]};
   s.list.unshift(empty);s.active=empty.id;v=empty;initConversation(s,v);
  }else{
   if(stopped(s))v.pending=true;
   delete v.temporary;v.transitionTicks=0;
   if(compact){if(options[id].cap<32){s.overlay='';s.notice='Use a fresh session for a model below 32k';return}captureSummary(v,options[id].name,'Switch')}
  }
  const level=['session','repo','user','repo'][s.scope];
  if(!quickPref(s,'models.model',s.scope===3?undefined:options[id].name,level)){s.overlay='';return}
  if(level!=='session'){
   delete v.settings.session['models.model'];
   if(s.scope===2&&prefSource(v,'models.model')!=='user')v.settings.session['models.model']=options[id].name;
   setRuntimePrefs(s,v,'models.model')
  }
  if(s.scope!==3&&s.pendingEffort[id]){
   s.saved[id]=s.pendingEffort[id];quickPref(s,'models.effort',s.pendingEffort[id]);v.effortFor=id+1
  }
  s.notice=(fresh?'New session':compact?'Compacted to 32k':scopes[s.scope]||'Using global default')+' · '+options[id].name;
  if(!fresh&&v.pending&&!stopped(s)){if(v.status==='Running')continueWork(s,v);else v.pending=false}
  s.overlay='';s.mode='chat';s.query='';s.index=s.list.indexOf(v);s.turn=Math.max(0,v.turns.length-1)
 }
 if(s.page==='overflow'){
  if(k==='Escape'){s.page='scope';return}
  if(d)s.path=1-s.path;
  if(k.startsWith('path:'))s.path=+k.slice(5);
  if(k==='Enter')s.page='confirming';
  return
 }
 if(s.page==='confirming'){
  if(k==='Escape'){s.page='overflow';return}
  if(k==='Enter'||k==='commit')apply();
  return
 }
 if(k==='Escape'){
  if(s.page==='scope'){s.page='list';s.warn='';return}
  if(s.page==='models'){s.page='providers';s.warn='';return}
  if(s.filter){s.filter='';s.target=choice(s);s.warn='';return}
  s.overlay='';return
 }
 if(s.page==='scope'){
  const n=repository(s).model==null?3:4;
  if(d)s.scope=(s.scope+d+n)%n;
  if(k.startsWith('scope:'))s.scope=+k.slice(6);
  if(k==='Enter'||k==='apply')apply();
  return
 }
 if(k.startsWith('model:')){open(+k.slice(6));return}
 if(k==='Backspace'||k.startsWith('search:')||k.length===1&&k>=' '&&k<='~'){
  s.filter=(k==='Backspace'?s.filter.slice(0,-1):k.startsWith('search:')?k.slice(7):s.filter+k).slice(0,35);
  s.target=matches(s)[0]?.id??choice(s);s.warn='';return
 }
 if(!list.length)return;
 if(d){s.target=list[(list.indexOf(m)+d+list.length)%list.length].id;s.warn=''}
 if(k==='Enter')open(s.target)
}
const catalog=[
 ['Settings','settings','','preferences configure'],
 ['Set preference','set','','value configuration key'],
 ['Configuration','config','','toml effective paths check reload edit'],
 ['Export preferences','exportprefs','','toml sanitized'], 
 ['New session','newSession','','start blank'],
 ['Permissions','permission','','permissions sandbox zcage ask to edit plan auto'],
 ['Audit decisions','decisions','','policy journal zcage permission history'],
 ['Export audit log','exportaudit','','json decisions zcage'],
 ['Attach files','filesDemo','','reference @ add files'],
 ['Exit zrig','exitApp','','quit'],
 ['Inspect operations','inspectDemo','','transcript diff changes evidence'],

 ['Rename this session','rename','','title name'],
 ['Clear input history','clearhistory','','delete erase prompts commands recall'],
 ['Search input history','search','Ctrl+R','find recall prompts commands reverse'],
 ['Open draft editor','editor','Ctrl+X','expand multiline compose'],
 ['Save input history','recall','','persist remember prompts commands restart storage'],
 ['Open session history','history','F3','conversation find search resume'],
 ['Return to previous session','previous','','back last switch'],
 ['Review context and cost','usage','F6','tokens budget price'],
 ['Change reasoning effort','effort','','thinking level'],
 ['Inspect subagents','subagents','F4','delegated work tasks activity'],
 ['Change model','model','F7','provider switch'],
 ['View command output','output','F5','logs terminal'],
 ['Switch sessions','switch','F2','jump resume'],
 ['Show keyboard shortcuts','help','F1','keys reference'],
 ['Review last test run','replay','Cargo plugin','plugin test results output cargo log'],
 ['Use Minimal','minimal','','style presentation'],
 ['Use Pulse','pulse','','style presentation'],
 ['Branch conversation','branch','','fork split history']
];
// Display names and slash spellings are separate from internal event names.
const slashName=id=>({permission:'permissions',filesDemo:'files',inspectDemo:'inspect',exitApp:'exit',newSession:'new'})[id]||id;
const inlineMenu=s=>s.overlay==='more'&&s.slash;
// The menu holds everything after the leading slash. A separator in the first
// token means a path. Slashes in arguments (e.g. /rename UI/UX) are data.
const pathTerm=term=>/^[^\s/]*\//.test(term);
// Argument providers own their suggestions and the action behind each selection.
// An argument list only replaces the inline rows, never the global F8 catalogue.
const cargoReplay={
 label:'Cargo plugin',verb:'Open',empty:'No matching test runs in this session.',
 suggest(s){
  return commandRows(s).flatMap((row,i)=>row.cmd.startsWith('cargo test ')?[{
   value:i,name:i===0?'latest':'previous',meta:row.cmd,tail:row.state+' · '+row.time,
   search:row.state+' '+row.exit,note:'Open '+row.owner+' output in F5 without running the tests again.'
  }]:[])
 },
 run(s,item){setOutput(s,'B');s.agent=item.value;s.tops[s.agent]=null}
};
const argumentProviders={
 recall:{
  label:'Save input history',verb:'Apply',empty:'Choose on or off.',
  suggest(s){
   const repo=repository(s);
   return [true,false].map(value=>({value,name:value?'on':'off',current:value===repo.saving,
    meta:value?'Save across restarts':'Keep in memory only',tail:s.identity+' · '+current(s).root.split('/').at(-1),
    disabled:repo.unavailable,note:repo.unavailable?'Storage unavailable. Using memory for this run.':
     value?'Save new prompts and commands locally for this agent and repo.':
      'Keep ↑ until exit. Previously saved entries stay on disk.'}))
  },
  run(s,item){
   const repo=repository(s);
   if(quickPref(s,'sessions.history',item.value,'agent')&&saveRecall(s,repo,item.value))s.notice=item.value?'Input history · Saving locally':'Input history · Memory only'
  }
 },
 model:{
  label:'Models',verb:'Review',empty:'No matching models.',
  suggest(s){
   return options.map(({name,p,cap,id})=>{
    const [provider,account,billing]=accounts[p],disabled=locked(s,id);
    return {value:id,name,meta:provider+' · '+account,search:provider,current:id===choice(s),
     disabled,tail:disabled?'Limit reached':cap+'k',
     note:disabled?'Account limit reached. Choose another provider.':
      tooLong(s,id)?'Context exceeds this window. Review options in F7.':
      billing+' · Choose where to apply '+name+' in F7.'}
   })
  },
  run(s,item){begin(s);selectKey(s,'model:'+item.value)}
 },
 rename:{
  label:'Session title',verb:'Rename',freeText:true,
  suggest(s,title){
   return title&&title.length<=40?[{name:title,value:title,note:'Current title · '+current(s).title}]:[]
  },
  run(s,item){current(s).title=item.value;s.notice='Renamed · '+item.value.slice(0,30)}
 },
 effort:{
  label:'Reasoning effort',verb:'Review',empty:'No matching effort levels.',
  suggest(s){
   const id=choice(s);
   return profiles[id][1].map((name,value)=>({name,value,current:name===effort(s,id),
    meta:options[id].name,note:'Review the reasoning effort before saving it for this model.'}))
  },
  run(s,item){editEffort(s,true);s.level=item.value}
 },
 usage:{
  label:'Usage',verb:'Open',empty:'No matching usage views.',
  suggest:()=>[['session',1,'Token usage and cost'],['context',0,'Context window and compaction'],['limits',2,'Connected account limits']]
   .map(([name,value,note])=>({name,value,note,tail:'F6'})),
  run(s,item,key){key('F6');s.tab=item.value}
 },
 permission:{
  label:'Permissions',verb:'Review',empty:'No matching permission modes.',
  suggest:s=>permissions.map((name,value)=>({name,value,current:value===(current(s).permission||0),
   note:'Review the permission mode before applying it to this session.'})),
  run(s,item){openPermissions(s,'mode',item.value)}
 },
 replay:cargoReplay
};
argumentProviders.permissions=argumentProviders.permission;
// Complete the highlighted public spelling without dispatching its action.
function commandCompletion(s,row,args){
 if(!row||row.disabled||args?.freeText)return null;
 const alias=args?args.alias:slashName(row[1]);
 const next=args?alias+' '+row.name:alias+(Object.hasOwn(argumentProviders,alias)?' ':'');
 return next===s.term||next.length>50?null:next
}
function slashArgs(s){
 if(!inlineMenu(s))return null;
 const match=/^([a-z]+) (.*)$/i.exec(s.term);
 if(!match)return null;
 const alias=match[1].toLowerCase(),query=match[2].trim();
 if(!Object.hasOwn(argumentProviders,alias))return null;
 if(alias==='replay'&&!prefValue(current(s),'plugins.cargo.enabled'))return null;
 const provider=argumentProviders[alias],rows=provider.suggest(s,query);
 if(provider.freeText)return {...provider,alias,items:rows,empty:query?'Use a title of up to 40 characters.':'Type a new session title.'};
 const words=query.toLowerCase().split(/ +/);
 const items=rows.filter(row=>words.every(word=>(row.name+' '+(row.search||'')).toLowerCase().includes(word)));
 return {...provider,alias,items}
}
function commands(s){
 const terms=s.term.trim().toLowerCase().replace(/^\//,'').split(/ +/);
 const rows=[...Object.entries(operatorActions).map(([id,[label]])=>[label,id,'','']),...Object.entries(apCommands).map(([id,n])=>[n,id,'','display']),...Object.entries(exCommands).map(([k,n])=>[n,k,k==='execution'?'F10':'','autonomy']),...Object.entries(pfCommands).map(([k,n])=>[n,k,'','evidence']),...Object.entries(obCommands).map(([k,n])=>[n,k,'','setup']),...Object.entries(rtCommands).map(([k,n])=>[n,k,'','inference workloads']),...kbCommands(s),...extCommands(s),...catalog.filter(r=>r[1]!=='replay'||prefValue(current(s),'plugins.cargo.enabled')),
  ...Object.entries(cxNames).map(([id,name])=>[name,id,'',id==='task'?'new fresh task':'context'])
 ];
 const match=row=>slashName(row[1]).toLowerCase().startsWith(terms[0]);
 const matches=s.overlay==='more'&&s.slash&&terms.length===1&&terms[0]&&rows.some(match)
   ?rows.filter(match):rows.filter(([name,id,shortcut,tags])=>terms.every(t=>[name,slashName(id),shortcut,tags].join(' ').toLowerCase().includes(t)));
 return matches
  .sort((a,b)=>(s.slash?Number(slashName(b[1])===s.term)-Number(slashName(a[1])===s.term):0)||a[0].localeCompare(b[0],'en',{sensitivity:'base'})||a[1].localeCompare(b[1],'en'))
}
function commandNote(s,id){
 if(Object.hasOwn(operatorActions,id))return operatorActions[id][3](s)?operatorActions[id][1]:'Unavailable · '+operatorActions[id][0];
 if(Object.hasOwn(apCommands,id))return apCommands[id]+' · Display and accessibility';
 if(Object.hasOwn(exCommands,id))return exCommands[id]+' · F10 Execution';
 if(Object.hasOwn(pfCommands,id))return pfCommands[id]+' · F9 Evidence';
 if(Object.hasOwn(obCommands,id))return obCommands[id]+' · Manage setup in this workshop.';
 if(Object.hasOwn(rtCommands,id))return rtCommands[id]+' · Review simulated models, policy and usage.';
 if(Object.hasOwn(cxNames,id))return ({context:'Inspect token use, pinned sources and cleanup.',compact:'Preview a summary. Add optional guidance.',tasks:'Inspect or resume a task in this session.',clear:'Clear working context and keep history.',pin:'Pin a source or add a note.',unpin:'Release pinned sources.',isolation:'Continuous, Explicit or Automatic.',task:'Begin an independent task or queue it.'})[id];
 if(id.startsWith('skill '))return 'Use this skill for the current task.';
 if(Object.hasOwn(knowledgeNames,id))return knowledgeNames[id]+' · Inspect sources and context usage.';
 const fresh=current(s).isolate!==false;
 return ({
  plugins:'Inspect commands, connected servers and tool access.',
  mcp:'Inspect MCP servers. Space lists simulated actions.',
  notes:'Insert a release prompt without sending it.',
  docreview:'Insert a prompt with a documentation resource.',
  'local.usage':'Build summary plugin · The built-in /usage command stays available.',
  settings:'Search preferences. Space explains the current value.',
  set:'Enter a key and value, then review where it applies.',
  config:'Inspect effective settings. Space lists file commands.',
  exportprefs:'Save portable preferences without credentials or grants.',
  newSession:'Keep this session and open a blank composer.',
  permission:'Ctrl+O · Review sandbox rules, modes and session grants.',
  decisions:'Inspect decisions for this session, including auto approvals.',
  exportaudit:'Export session decisions to a local JSON file.',
  filesDemo:'Find a file or symbol. Enter references it. Tab attaches it.',
  exitApp:'Review active work before ending this invocation.',
  inspectDemo:'Inspect reads, edits, test results and the latest diff.',
  rename:'Change the title shown in Switch and History.',
  clearhistory:'Review clearing input history for this agent and repository.',
  editor:'Edit the full draft. Ctrl+X applies changes. Esc cancels.',
  search:'Find text anywhere in earlier prompts and slash commands.',
  recall:repository(s).unavailable?'Storage unavailable. Using memory for this run.':
   'Save across restarts · '+(repository(s).saving?'On':'Off')+' · '+s.identity+' · '+current(s).root,
  history:'Browse earlier turns and branch from a selected reply.',
  previous:'Return to the last conversation with its draft intact.',
  usage:'Check token usage, context space and account limits.',
  effort:'Choose how much reasoning the active model should use.',
  subagents:'See what each subagent is doing in this session.',
  model:'Choose a model and decide where the change applies.',
  output:'Browse commands and their output for this session.',
  switch:'Find another session and resume it with its saved draft.',
  help:'See the permanent assignments for F1 through F10.',
  replay:'Open the latest test log without running the tests again.',
  minimal:'Use the simpler composer and turn off spinner animation.',
  pulse:'Show the framed composer and animated activity indicator.',
  branch:'Choose a turn in this session to start a new conversation.',
  task:fresh?'Start with fresh context. Earlier turns stay in History.':'Continue with earlier turns in context.',
  isolation:fresh?'Keep the current context when starting the next task.':'Give the next task a fresh context window.'
 })[id]||''
}
function compact(s){return !s.unified&&!s.find&&!s.slash}
const delegation=[
 {name:'Run export tests',role:'Test',model:'Gemini Flash',goal:'Run the JSON and CSV export tests on Linux.',live:'Running CSV tests · 18 of 24 passed',done:'All 24 export tests passed.',path:'tests/export_csv.rs:42',time:32,end:48,input:4200,out:490,log:['$ cargo test --test export_csv','test empty_report ... ok','test quoted_field ... ok']},
 {name:'Review the patch',role:'Review',model:'Claude Opus',goal:'Review the export changes for compatibility.',live:'Comparing the new columns with the previous release',done:'CSV column order changed. Keep the original order.',path:'src/report/csv.rs:71',time:19,end:44,input:8100,out:830,log:['Read src/report/csv.rs','Read tests/fixtures/report.csv','Compare headers with the last release']},
 {name:'Trace export calls',role:'Explore',model:'Gemini Flash',goal:'Find the code paths that produce a report.',done:'Both formats use the same record writer.',path:'src/report/writer.rs:36',time:8,end:8,input:1750,out:210,log:['zexplore · Search for report writers','12 matches in 4 files','2 callers of write_record']},
 {name:'Fix CSV quoting',role:'Edit',model:'Claude Sonnet',goal:'Preserve commas and quotes in report names.',done:'Escaped embedded quotes and added 3 test cases.',path:'src/report/csv.rs:105',time:41,end:41,input:6500,out:1200,log:['Edit src/report/csv.rs','Add 3 cases in tests/export_csv.rs','cargo fmt --check · passed']}
];
function workers(s){
 if(!lab(s))return [];
 const job=current(s).job;
 if(job&&(['plan','tour'].includes(job.kind)||job.clock<36))return [];
 return delegation.slice(0,job?job.concurrency===1&&s.stage===0?1:2:4).map((w,i)=>{
  if(job?.offline&&i===0)w={...w,log:['$ cargo test --offline','Using local Cargo cache','Testing the export fixtures']};
  if(job){
   const model=job.roles?.[i];
   if(model)w={...w,model};
  }
  if(job&&i===1)w={...w,done:'Column order matches the last release.'};
  if(job&&i===0&&job.fail)w={...w,done:'23 passed · 1 failed'};
  const halted=s.halts[i],done=!halted&&(i>=2||i<s.stage),elapsed=done?w.end:w.time+(s.stage===1?16:Math.max(0,s.passed-18));
  return {...w,i,turn:current(s).job?current(s).job.turn:i<2?3:i===2?1:2,done,halted:!!halted,elapsed:halted||elapsed+'s',text:halted?(i?'Review incomplete · No verdict':s.passed+' passed · '+(24-s.passed)+' tests unfinished'):done?w.done:i===0?'Running CSV tests · '+s.passed+' of 24 passed':w.live,status:halted?'Stopped':done?'Done':'Running'}
 })
}
function runningCount(s){
 return workers(s).filter(w=>w.status==='Running').length
}
function summary(rows){
 return ['Running','Done','Stopped'].map(label=>{
  const n=rows.filter(w=>w.status===label).length;
  return n?n+' '+label.toLowerCase():''
 }).filter(Boolean).join(' · ')
}
function sections(s){
 const all=workers(s),turn=current(s).turns.length;
 const front=all.filter(w=>w.status==='Running'||w.turn===turn);
 const past=all.filter(w=>w.status!=='Running'&&w.turn<turn);
 const ids=front.map(w=>w.i);
 if(past.length)ids.push(-1);
 if(s.older)ids.push(...past.map(w=>w.i));
 return {front,past,ids}
}
function syncList(s){
 const {front,past,ids}=sections(s);
 if(!s.active||!ids.length)return;
 if(s.detail&&past.some(w=>w.i===s.worker))s.older=true;
 else if(!ids.includes(s.worker)){s.worker=front[0]?.i??-1;s.detail=0}
}
function reportProgress(s){
 const parent=current(s),[tests,review]=workers(s);
 if(parent.job){if(s.halts[0]&&s.halts[1])finishWork(s,parent,'Both subagents stopped.');return}
 const pending=workers(s).some(w=>w.status==='Running');
 parent.status=pending?'Running':'Saved';
 const t=tests.halted?'Tests stopped after '+s.passed+' passes.':tests.done?'All 24 tests passed.':'Tests still running.';
 const r=review.halted?'Review stopped. No verdict.':review.done?'Review flagged column order.':'Review still running.';
 parent.turns[2][1]=t+' '+r;
 if(s.demoTurn)parent.turns[3][1]=t+' '+r;
 syncList(s);
}
const cases=['empty_report','blank_name','utf8_names','line_endings','write_header','stable_order','single_row','large_report','stream_write','no_records','empty_column','json_fields','json_types','null_values','csv_header','csv_utf8','csv_empty_value','csv_quoted_name','csv_embedded_quote','csv_comma_in_name','csv_newline','csv_trailing_space','csv_round_trip','csv_final_record'];
function commandRows(s){
 return localRows(s).concat(current(s).ext?.calls||[])
}
function localRows(s){
 const network=current(s).job?.blocks;
 const blocked={cmd:'cargo test',owner:'Main',time:'1.3s',state:'Failed',exit:'Exit 101',live:false,
  lines:['Updating crates.io index','zcage · Network blocked by project policy','Destination · crates.io:443','Attempts · '+network,'error: could not download a dependency']};
 if(!lab(s)||!workers(s).length)return network?[blocked]:[];
 const test=workers(s)[0],ended=test.done||test.halted;
 const lines=['Finished test profile in 1.82s','Running tests/export.rs','', 'running 24 tests','test setup: loading export fixtures from tests/fixtures/reports/monthly/customer_names_with_embedded_quotes.csv',...cases.slice(0,test.done?24:s.passed).map(n=>'test export::'+n+' ... ok')];
 const failed=test.done&&current(s).job?.fail;
 if(failed){const index=lines.findIndex(t=>t.includes('csv_quoted_name'));if(index>=0)lines[index]='test export::csv_quoted_name ... FAILED'}
 if(test.done)lines.push(failed?'test result: FAILED. 23 passed, 1 failed':'test result: ok. 24 passed, 0 failed, 0 ignored');
 if(test.halted)lines.push('Stopped by user · '+s.passed+' of 24 finished');
 if(network)return [{cmd:'cargo test --offline',owner:'Test',time:test.elapsed,state:failed?'Failed':test.status,
  lines:['Using local Cargo cache',...lines],live:!ended,exit:failed?'Exit 101':test.done?'Exit 0':test.halted?'Stopped':'Following'},blocked];
 return [
 {cmd:'cargo test --test export',owner:'Test',time:test.elapsed,state:failed?'Failed':test.status,lines,live:!ended,exit:failed?'Exit 101':test.done?'Exit 0':test.halted?'Stopped':'Following'},
 {cmd:'cargo fmt --check',owner:'Main',time:'1.2s',state:'Done',exit:'Exit 0',lines:[]},
 {cmd:'git diff --stat',owner:'Main',time:'0.1s',state:'Done',exit:'Exit 0',lines:['src/report/csv.rs    |  9 ++++++---','tests/export.rs      | 14 ++++++++++++++','2 files changed, 20 insertions(+), 3 deletions(-)']},
 {cmd:'cargo test --test export',owner:'Main',time:'6.4s',state:'Failed',exit:'Exit 101',lines:['Running tests/export.rs','running 21 tests',...cases.slice(0,17).map(n=>'test export::'+n+' ... ok'),'test export::csv_quoted_name ... FAILED',...cases.slice(18,21).map(n=>'test export::'+n+' ... ok'),'failures:','    export::csv_quoted_name','assertion failed at tests/export.rs:42: the CSV writer must quote fields containing a comma so readers treat names as one column.','  expected: "Walker, Alex",California,2026-12-23,Monthly report,Ready for review','    actual: Walker, Alex,California,2026-12-23,Monthly report,Ready for review','test result: FAILED. 20 passed; 1 failed','error: test failed, to rerun pass --test export']}
 ]
}
function displayRows(s,lines){
 const preview=s.output==='A',width=preview?61:(s.screenCols||76)-6,height=preview?4:(s.screenRows||24)-3;
 const wrap=!preview&&s.wrap;
 const limit=lines.reduce((a,t)=>Math.max(a,t.length-width+1),0);
 const offset=preview||wrap?0:Math.min(limit,s.offsets[s.agent]||0);
 const rows=[];
 lines.forEach((t,idx)=>{
  if(!wrap){
   const more=t.length>offset+width;
   rows.push({idx,col:0,more,text:t.slice(offset,offset+width-(more?1:0))});
   return
  }
  let col=0;
  do{
   const room=width-(col?2:0);
   let next=Math.min(t.length,col+room);
   if(next<t.length){
    const space=t.lastIndexOf(' ',next-1);
    if(space>=col+Math.floor(room/2))next=space+1
   }
   rows.push({idx,col,text:t.slice(col,next)});
   col=next
  }while(col<t.length)
 });
 const anchor=s.tops[s.agent],max=Math.max(0,rows.length-height);
 let top=max;
 if(anchor){
  top=0;
  for(let i=0;i<rows.length;i++){
   if(rows[i].idx>anchor.idx||rows[i].idx===anchor.idx&&rows[i].col>anchor.col)break;
   top=Math.min(i,max)
  }
 }
 return {rows,top,height,max,offset,limit}
}
function logMatches(s,lines){
 const q=s.logFind,needle=q.text.toLowerCase(),hits=[];
 if(needle)lines.forEach((line,idx)=>{
  const t=line.toLowerCase();
  for(let from=0;;){
   const col=t.indexOf(needle,from);
   if(col<0)break;
   from=col+needle.length;
   hits.push({idx,col,end:from})
  }
 });
 let at=q.at;
 if(q.edit&&hits.length){
  const {rows,top,max}=displayRows(s,lines);
  const start=rows[top];
  at=top===max?hits.length-1:hits.findIndex(h=>h.idx>start.idx||h.idx===start.idx&&h.end>start.col);
  if(at<0)at=hits.length-1
 }
 return {hits,at}
}
function jumpHit(s,lines,step){
 const q=s.logFind,{hits,at}=logMatches(s,lines);
 if(!hits.length)return;
 q.edit=false;q.at=(at+step+hits.length)%hits.length;
 const hit=hits[q.at],{rows,top,max,height,offset,limit}=displayRows(s,lines);
 if(!s.wrap){
  const width=(s.screenCols||76)-7;
  if(hit.col<offset||hit.end>offset+width)s.offsets[s.agent]=Math.min(limit,Math.max(0,hit.col-Math.min(5,Math.max(0,width-q.text.length))))
 }
 const first=rows.findIndex(r=>r.idx===hit.idx&&(!s.wrap||r.col+r.text.length>hit.col));
 let last=first;
 while(rows[last+1]?.idx===hit.idx&&rows[last+1].col<hit.end)last++;
 const next=first<top||last>=top+height?Math.min(max,Math.max(0,first-3)):top;
 const r=rows[next];
 s.tops[s.agent]=next===max?null:{idx:r.idx,col:r.col}
}
function logKey(s,k){
 const q=s.logFind;
 if(q&&k==='Escape'){s.logFind=null;return true}
 if(q&&k.startsWith('logInput:')){q.text=k.slice(9,169);q.edit=true;return true}
 if(q?.edit){
  if(k==='Backspace'){q.text=q.text.slice(0,-1);return true}
  if(k.length===1&&k>=' '&&k<='~'){if(q.text.length<160)q.text+=k;return true}
 }
 if(k==='/'||k==='findLog'){s.logFind={text:'',at:0,edit:true};return true}
 if(!q)return false;
 if(k==='Enter'||k==='n'||k==='N'){
  jumpHit(s,commandRows(s)[s.agent].lines,k==='Enter'?0:k==='n'?1:-1);return true
 }
 if(['ArrowLeft','ArrowRight','a','b','A','B','layoutA','layoutB','failureDemo','reset','show','openList','nextEvent','taskDemo','emptyDemo','usageDemo','contextDemo','switchDemo','pressureDemo','ask','approve','long','limit','effort','slashDemo'].includes(k)||/^F(?:[1-9]|10)$/.test(k)||k.startsWith('pickCmd:'))s.logFind=null;
 return false
}
function setOutput(s,layout){
 s.defaultOutput='A';s.output=layout;s.backOutput=layout==='B'?'A':'';s.overlay='output';s.mode='chat';s.confirm=false;
}
// Snapshot the visible rows during a drag. Source offsets ignore display-only cells.
function copyControls(player,write,redraw){
 let drag=null,notice='',timer,serial=0;
 function clear(){
  clearTimeout(timer);serial++;drag=null;notice=''
 }
 function status(msg,token){
  if(token!==serial)return;
  notice=msg;redraw();
  timer=setTimeout(()=>{if(serial===token){clear();redraw()}},1650)
 }
 function copy(text,what){
  const token=++serial;
  if(!text){status('Nothing to copy',token);return}
  const done=result=>status(result||'✓ Copied '+what,token);
  try{
   const result=write(text);
   if(result?.then)result.then(done,()=>done('Copy blocked'));
   else done(result)
  }catch{done('Copy blocked')}
 }
 function key(k){
  const s=player.state;
  clear();
  if(s.overlay==='proof'&&!s.pf.edit&&!s.prefix&&k==='c'){copy(pfRef(s),'reference');return}
  if(['Y','y','copyOutput'].includes(k)&&s.overlay==='usage'&&s.sub==='result'&&!s.prefix){
   copy(inspected(s).text,'result');return
  }
  if((k==='Y'||k==='y'||k==='copyOutput')&&s.overlay==='usage'&&s.sub==='summary'&&!s.prefix){
   copy(summaryAt(s).request.summary,'summary');return
  }
  if((k==='Y'||k==='y'||k==='copyOutput')&&s.overlay==='output'&&!s.logFind?.edit&&!s.prefix){
   const lines=commandRows(s)[s.agent]?.lines||[];
   copy(lines.join('\n'),lines.length+(lines.length===1?' line':' lines'));return
  }
  player.key(k);if(s.copyLog!==undefined){copy(s.copyLog,'output');delete s.copyLog}if(s.copyProof){copy(s.copyProof,'reference');delete s.copyProof}
 }
 function bounds(g,x,y){
  return {x:Math.min(g[0].length-1,Math.max(x,0)),y:Math.min(g.length-1,Math.max(y,0))}
 }
 function down(x,y){
  clear();
  const g=player.grid(),p=bounds(g,x,y);
  drag={g,start:p,end:p,held:true,log:!!g[p.y].source};
 }
 function move(x,y){
  if(!drag?.held)return;
  drag.end=bounds(drag.g,x,y);
  redraw()
 }
 function selected(){
  const {g,start,end,log}=drag;
  if(start.x===end.x&&start.y===end.y)return [];
  const [a,b]=(start.y>end.y||start.y===end.y&&start.x>end.x)?[end,start]:[start,end];
  const lines=[];
  for(let y=a.y;y<=b.y;y++){
   const row=g[y],src=row.source;
   if(log&&!src)continue;
   const framed=row[2]?.[0]==='│'&&row[73]?.[0]==='│';
   const left=src?src.x:framed?3:0,right=src?src.x+src.text.length:framed?73:row.length;
   const lo=Math.max(left,y===a.y?a.x:left),hi=Math.min(right,y===b.y?b.x+1:right);
   let text=hi>lo?row.slice(lo,hi).map(c=>c[0]).join(''):'';
   if(!src)text=text.trimEnd();
   lines.push({y,lo,hi:lo+text.length,text,idx:src?.idx})
  }
  return lines
 }
 function up(x,y){
  if(!drag?.held)return false;
  drag.end=bounds(drag.g,x,y);drag.held=false;
  const parts=selected();
  if(!parts.length){clear();redraw();return false}
  let text='';
  for(let i=0;i<parts.length;i++){
   const p=parts[i];
   if(i&&(p.idx==null||parts[i-1].idx!==p.idx))text+='\n';
   text+=p.text
  }
  if(player.state.overlay==='setup'&&['waiting','secret'].includes(player.state.ob.page)){clear();return true}
  if(text.trim()&&prefValue(current(player.state),'output.copy'))copy(text,'selection');else if(!text.trim())clear();
  redraw();return true
 }
 function grid(){
  const s=player.state;
  if(!drag&&!notice)return player.grid();
  const original=drag?.g||player.grid(),g=original.map(row=>row.map(c=>c.slice()));
  if(drag)for(const {y,lo,hi} of selected())for(let x=lo;x<hi;x++){
   const cell=g[y][x];cell[1]=night;cell[2]=sky;cell[3]=1
  }
  if(notice){
   const row=g[g.length-2],bad=notice.includes('blocked')||notice.includes('Nothing');
   const msg=' '+notice+' ';
   for(let x=0;x<row.length;x++)row[x]=[msg[x]||' ',bad?amber:mint,navy,1,''];
   if(s.overlay==='output'&&s.output==='B'){
    const tail=s.logFind?'Esc Clear':'Esc List';
    for(let i=0;i<tail.length;i++)row[row.length-tail.length-1+i]=[tail[i],dim,navy,0,'Escape']
   }
  }
  return g
 }
 return {key,grid,down,move,up,clear,get held(){return !!drag?.held}}
}
const policyFor=u=>u.policy??0;
// Each event owns the exact immutable summary string in the simulated model request.
// The UI only wraps it for display. No provider calls or disk storage in this demo.
const compactions=u=>u.compactions||[];
const summaryAt=s=>compactions(current(s))[s.event];
const narrowSummary=entry=>displayRows({output:'B',agent:0,screenCols:72,wrap:true,offsets:[],tops:[]},entry.request.summary.split('\n')).rows;
function recordCompaction(u,model,trigger,before,after,summary,at,turn=u.turns.length){
 const list=u.compactions??=[];
 const time=at??Math.max(Date.now(),(list[0]?.at||0)+1000);
 const request=Object.freeze({model,summary});
 const source=turn&&u.turns[turn-1]?Object.freeze({session:u.id,turn,messages:Object.freeze([...u.turns[turn-1]])}):null;
 const event=Object.freeze({id:list.length+1,at:time,trigger,before,after,request,source});
 list.unshift(event);
 return event
}
function exampleHistory(u){
 const now=Date.now();
 recordCompaction(u,'Gemini Pro','Manual',96,24,
  'Fix CSV quoting on fix/export. A comma in a customer name creates an extra column.\n\nReproduce with the export tests. Check the JSON path before changing the shared writer.',now-56*60000,1);
 recordCompaction(u,'Gemini Pro','Auto',177,29,
  'The failing test is export::csv_quoted_name in tests/export.rs. The CSV writer emits Walker, Alex as two fields.\n\nQuote fields containing commas, quotes or newlines. Double embedded quotes. Leave the JSON writer unchanged.',now-29*60000,2);
 recordCompaction(u,'Gemini Pro','Auto',182,32,
  'CSV quoting is fixed on fix/export. The writer now quotes fields containing commas and doubles embedded quotes.\n\nThe user asked to check both formats before merging.\n\nWait for the CSV and JSON tests and the column-order review. Do not merge until both checks finish.',now-6*60000)
}
function captureSummary(u,model,trigger){
 extReset(u);
 const latest=u.turns.at(-1);
 const text=[u.title+' · '+u.ref,latest?'User: '+latest[0]+'\nAgent: '+latest[1]:'No messages yet.'].join('\n\n');
 recordCompaction(u,model,trigger,u.pct,32,text);
 if(u.id===1&&!u.firstTrim&&!(u.fresh&&u.taskAt!==undefined))u.firstTrim=compactions(u)[0].id;
 u.before=u.pct;u.pct=32;u.compacted=true
}
function checkpointStamp(event){
 const d=new Date(event.at),pad=n=>String(n).padStart(2,'0');
 return d.toLocaleDateString('en-US',{month:'short',day:'2-digit'})+' '+[d.getHours(),d.getMinutes(),d.getSeconds()].map(pad).join(':')
}
// Keep a reference to the source turn and preserve its text at the boundary.
// A test in flight can later update the last reply in the live conversation.
function originalView(s){
 const link=s.fromCompaction;
 const source=link.source;
 const turn=link.position===source.turn?source.messages:current(s).turns[link.position-1];
 if(!turn)return [];
 const rows=[];
 for(let who=0;who<2;who++){
  if(who)rows.push({space:true});
  const parts=displayRows({output:'B',agent:0,screenCols:63,wrap:true,offsets:[],tops:[]},turn[who].split('\n')).rows;
  parts.forEach(({idx,text},i)=>rows.push({who,first:i===0,text,idx:who+'-'+idx}))
 }
 return rows
}
function openOriginal(s){
 const event=summaryAt(s),source=event?.source;
 if(!source||source.session!==s.active)return;
 s.fromCompaction={event,source,position:source.turn,top:0,sub:s.sub,mode:s.mode,query:s.query,index:s.index,turn:s.turn,summaryTop:s.summaryTop};
 s.overlay='';s.mode='history';s.query='';s.index=s.list.findIndex(v=>v.id===s.active);s.turn=source.turn-1;
}
function originalKey(s,k){
 const link=s.fromCompaction;
 if(k==='Escape'||k==='F6'||k==='F3'){
  const {event,mode,query,index,turn,summaryTop,sub}=link;
  const pos=compactions(current(s)).indexOf(event);
  Object.assign(s,{overlay:'usage',tab:0,mode,query,index,turn,sub:pos<0?'':sub,summaryTop,event:Math.max(0,pos),fromCompaction:null});
  return true
 }
 if(k==='ArrowLeft'||k==='ArrowRight'||k==='toBoundary'){
  link.position=k==='toBoundary'?link.source.turn:Math.min(link.source.turn,Math.max(1,link.position+(k==='ArrowLeft'?-1:1)));
  s.turn=link.position-1;link.top=0;return true
 }
 const delta={ArrowUp:-1,ArrowDown:1,PageUp:-6,PageDown:6,Home:-Infinity,End:Infinity}[k];
 if(delta!==undefined){
  link.top=Math.min(Math.max(0,originalView(s).length-6),Math.max(0,link.top+delta));return true
 }
 if(k==='style'){if(s.gate==='open')quickPref(s,'appearance.style',s.min?'Pulse':'Minimal','user');else s.min=!s.min;return true}
 if(k==='pressureDemo'&&policyFor(current(s))===0)return false;
 if(/^F[124578]$/.test(k)||['reset','show','usageDemo','contextDemo','limitsDemo','pressureDemo','limit','moreWindows','missingDemo','switchDemo','long','effort','approve','ask','slashDemo'].includes(k)){
  s.fromCompaction=null;s.mode='chat';s.sub='';return false
 }
 return true
}
// Fixture records represent individual results in the active context. Token counts
// are example metadata. Inspecting a result never executes the original call.
const toolNames=['All','Files','Shell','zexplore'];
function toolExamples(){
 const labels=['Quarterly export','Monthly report','Client, archived','Team "Blue"','Sales, West','Partner review'];
 const styles=['csv','json','tsv','html','text','yaml'];
 const fields=['account','comment','created','country','id','name','status','title'];
 const list=(n,fn)=>Array.from({length:n},(_,i)=>fn(i)).join('\n');
 const escapeCsv=str=>/[",]/.test(str)?'"'+str.replace(/"/g,'""')+'"':str;
 const record=i=>[10001+i,escapeCsv(labels[i%6]),'2026-12-'+String(1+i%28).padStart(2,'0'),['ready','sent','open'][i%3],(i*41+77)%991].join(',');
 const tests=list(480,i=>'test '+styles[i%6]+'::'+fields[Math.floor(i/6)%8]+'_'+['quoted','empty','utf8','spaces','lowercase','uppercase','numeric','comma','trim','long'][Math.floor(i/48)]+' ... ok');
 const fixtures=[
  [2,'cargo test --all-targets',12600,'Running tests/exports.rs\n\nrunning 600 tests\n'+tests+'\n'+list(120,i=>'test report::export_'+i+' ... ok')+'\n\ntest result: ok. 600 passed, 0 failed',false,3],
  [1,'tests/fixtures/legacy.csv',7600,'id,title,date,status,rows\n'+list(320,i=>record(800+i)),false,2],
  [3,'refs CsvWriter',1800,'CsvWriter · 72 references\n'+list(72,i=>'src/'+styles[i%6]+'/writer.rs:'+(12+4*Math.floor(i/6))+'  let w = CsvWriter::new(buffer);'),false,1],
  [1,'tests/fixtures/reports.csv',10800,'id,title,date,status,rows\n'+list(464,record)],
  [2,'cargo test --workspace',10000,'   Compiling reports v0.1.0\n    Finished test profile in 2.14s\n     Running tests/report_formats.rs\n\nrunning 480 tests\n'+tests+'\n\ntest result: ok. 480 passed, 0 failed'],
  [1,'tests/export_formats.rs',5200,'use reports::{encode, decode};\nuse fixtures::sample;\n\n'+list(90,i=>'#[test]\nfn '+styles[i%6]+'_round_trip_'+(i+1)+'() {\n    let report = sample('+(i+1)+');\n    let data = encode(&report, "'+styles[i%6]+'").unwrap();\n    assert_eq!(decode(&data).unwrap(), report);\n}\n')],
  [1,'tests/fixtures/customers.csv',3000,'id,name,region,active\n'+list(200,i=>(700+i)+','+escapeCsv(['Walker, Alex','Rivera, Alex','Lee, Sam','Miller, Robin'][i%4])+','+['West','East','Central'][i%3]+','+(i%3!==0)),true],
  [3,'refs write_record',2400,'write_record · 96 references\n'+list(96,i=>'src/'+styles[i%6]+'/writer.rs:'+(28+9*Math.floor(i/6))+'  writer.write_record(&row)?;')],
  [2,'git diff -- tests/fixtures/reports.csv',2000,'diff --git a/tests/fixtures/reports.csv b/tests/fixtures/reports.csv\n--- a/tests/fixtures/reports.csv\n+++ b/tests/fixtures/reports.csv\n@@ -1,1 +1,81 @@\n id,title,date,status,rows\n'+list(80,i=>'+'+record(i)),true],
  [3,'callers CsvWriter::new',600,'CsvWriter::new · 24 callers\n'+list(24,i=>['src/report/csv.rs','src/report/stream.rs','tests/report.rs'][i%3]+':'+(16+7*i)+'  let mut csv = CsvWriter::new(out);')]
 ];
 return fixtures.map(([type,label,count,text,kept,removed])=>({type,label,count,text,kept,removed,lines:text.split('\n')})).sort((a,b)=>b.count-a.count)
}
const fixtures=toolExamples();
function toolCalls(u,tab=0){
 if(tab===2)return [];
 if(u.id!==1&&u.job){
  if(!tab&&(u.compacted||u.fresh&&u.taskAt===u.turns.length))return [];
  return fixtures.slice(-2).map(r=>({...r,count:Math.min(400,r.count)}))
 }
 if(u.id!==1)return [];
 if(tab===1)return fixtures;
 if(u.fresh&&u.taskAt!==undefined||u.cx&&u.compacted)return [];
 return fixtures.filter((r,i)=>!u.cx?.removed.includes('tool'+i)&&!r.removed&&(!u.firstTrim||r.kept))
}
function retention(u,entry){
 if(entry.removed)return 'Compacted';
 if(u.firstTrim&&!entry.kept)return 'Compacted';
 return u.fresh&&u.taskAt!==undefined?'Prior task':'Active'
}
function toolSum(calls,type=0){
 return calls.reduce((n,r)=>n+(!type||type===r.type?r.count:0),0)
}
function ranked(s){return toolCalls(current(s),s.tab).filter(r=>!s.toolType||r.type===s.toolType)}
const inspected=s=>ranked(s)[s.toolIndex];
function wrappedCall(entry){
 return entry.parts??=displayRows({output:'B',agent:0,screenCols:66,wrap:true,offsets:[],tops:[]},entry.lines).rows
}
function toolKey(s,k){
 const calls=ranked(s);
 if(k==='Escape'){
  if(s.sub==='result')s.sub='tools';else s.sub='';
  return
 }
 if(!calls.length){s.sub='';return}
 const step={ArrowLeft:-1,ArrowRight:1}[k]||0;
 const delta={ArrowUp:-1,ArrowDown:1,Home:-Infinity,End:Infinity,PageUp:-7,PageDown:7}[k]||0;
 const bound=(i,n)=>Math.min(Math.max(i,0),n-1);
 if(s.sub==='result'){
  if(step){s.toolIndex=bound(s.toolIndex+step,calls.length);s.toolTop=0}
  if(delta)s.toolTop=bound(s.toolTop+delta,Math.max(1,wrappedCall(inspected(s)).length-6));
  return
 }
 if(step||k.startsWith('filterTools:')){
  const types=[0,1,2,3].filter(i=>toolSum(toolCalls(current(s),s.tab),i));
  const target=step?types[(types.indexOf(s.toolType)+step+types.length)%types.length]:Number(k.slice(12));
  if(types.includes(target)){s.toolType=target;s.toolIndex=0}
 }else if(k.startsWith('pickTool:'))s.toolIndex=bound(Number(k.slice(9)),calls.length);
 else if(delta)s.toolIndex=bound(s.toolIndex+delta,calls.length);
 else if(k==='Enter'){s.sub='result';s.toolTop=0}
}
// Simulated provider responses. Each entry is a separate allowance with
// an independent reset. Unknown values stay null, never a synthetic zero.
// Warning state belongs to one account and one provider window, independent
// of the model selected on that account. Missing data is never a threshold crossing.
const warnLevel=n=>!Number.isFinite(n)?0:n<=5?2:n<=20?1:0;
const warnColor=(level,normal)=>level===2?red:level===1?amber:normal;
const currentProvider=s=>options[choice(s)].p;
function accountLevel(s,p){
 return Math.max(0,...(s.quota[p]||[]).map(w=>warnLevel(w.left)))
}
function updateWindow(s,p,i,remaining,resetTime,newWindow=false){
 const w=s.quota[p]?.[i];
 if(!w||!Number.isFinite(remaining))return;
 if(newWindow){w.warned=0;s.alerts=s.alerts.filter(a=>a.w!==w)}
 const prior=warnLevel(w.left),level=warnLevel(remaining);
 w.left=remaining;w.reset=resetTime;
 // Drop a superseded notice if a reading skips a threshold or recovers.
 s.alerts=s.alerts.filter(a=>a.w!==w||a.level===level&&remaining>0);
 if(level>prior&&level>(w.warned||0)&&remaining>0&&!newWindow){
  w.warned=level;
  if(p===currentProvider(s)){
   s.alerts.push({p,w,level,ticks:32});
   s.alerts.sort((a,b)=>b.level-a.level)
  }
 }
}
function currentAlert(s){
 if(s.overlay||s.mode!=='chat'||s.confirm||current(s).transitionTicks>0||s.compactTicks||stopped(s)||current(s).pending)return null;
 return s.alerts.find(a=>a.p===currentProvider(s))
}
function simulateWindow(s,i){
 const p=currentProvider(s),w=s.quota[p]?.[i];
 if(!w||s.limited===p||s.targetStop!==null)return;
 const step=warnLevel(w.left),refill=step===2;
 s.fromCompaction=null;s.mode='chat';s.overlay='';s.sub='';s.confirm=false;s.missing=false;
 updateWindow(s,p,i,[20,5,100][step],(i?['2d 11h','1d 03h','7d 00h']:['1h 12m','38m','5h 00m'])[step],refill)
}
function allowances(s){
 const groups=[
  ...[0,2].map(p=>({p,windows:s.quota[p].map((w,i)=>[i?'Weekly':'5 hours',w.left,w.reset])})),
  {p:1,windows:[['API billing',null,null]]}
 ];
 if(s.extraWindows){
  groups[0].windows.push(['Daily',47,'7h 15m'],['Monthly',51,'8d 07h']);
  groups[1].windows.push(['Opus week',35,'2d 11h'],['Sonnet week',91,'2d 11h']);
  groups[2].windows=[['Per minute',93,'34s'],['Daily',58,'7h 15m']]
 }
 const rows=[];
 const gaps=groups.reduce((sum,v)=>sum+v.windows.length,0)+groups.length-1<=7;
 for(const {p,windows} of groups){
  if(gaps&&rows.length)rows.push(null);
  windows.forEach(([label,remaining,reset],i)=>{
   const blocked=s.limited===p&&i===0;
   if(s.missing&&(p===2&&i===1||p===0&&i===0)){remaining=null;reset=null}
   if(s.missing&&p===0&&i===1)reset=null;
   if(blocked){
    remaining=0;reset=remainingSecs(s)+'s';
    if(label==='API billing')label='API limit'
   }
   rows.push({p,label,remaining,reset,first:i===0,blocked})
  })
 }
 const max=rows.length-7,top=Math.min(Math.max(max,0),s.limitTop);
 return {rows,top,max:Math.max(max,0)}
}
// Local state machine. The sample provider announces a refill after eight
// seconds. Only that event releases paused work. No messages are submitted.
const mainModel=(s,v)=>v.override??v.configModel??repository(s,v).model??s.global;
const backupList=s=>[-1,...[4,5,0,1,2,3].filter(id=>options[id].p!==options[mainModel(s,current(s))].p)];
const remainingSecs=s=>Math.ceil(s.resetTicks/8);
function fallbackProblem(s,v,id){
 if(id==null||id===-1)return 'Fallback off';
 if(options[id].p===options[mainModel(s,v)].p||locked(s,id))return 'Fallback unavailable';
 if((v.pct||0)>options[id].cap)return 'Context too large';
 return ''
}
function openFallback(s){
 s.overlay='usage';s.tab=2;s.sub='backup';s.confirm=false;s.fromCompaction=null;s.mode='chat';
 s.backupIndex=Math.max(0,backupList(s).indexOf(current(s).backup))
}
function continueWork(s,v,model){
 v.pending=false;
 if(v.id===1&&!v.job&&!v.work?.stage)v.playSample=true;
 if(s.active===v.id){
  s.notice='';s.compactTicks=0;
  v.transition=model===undefined?'Resumed · '+options[v.temporary??mainModel(s,v)].name:'Fallback · '+options[model].name;
  v.transitionTicks=32
 }
}
function recordSwitch(v,from,to,back=false){
 if(from===to)return;
 const turn=v.turns.length+(back?1:0);
 const event={turn,from:options[from].name,to:options[to].name,back,
  reason:back?'Allowance reset':'Usage limit reached',
  prior:back?'':v.turns.at(-1)?.[1]||''};
 (v.switches??=[]).push(event);
 v.transition=(back?'Back to ':'Fallback · ')+event.to;
 v.transitionTicks=32
}
function beginTurn(s,v){
 if(v.temporary==null||locked(s,mainModel(s,v)))return;
 recordSwitch(v,v.temporary,mainModel(s,v),true);
 delete v.temporary
}
function useBackup(s,v){
 if(!v.pending||v.status!=='Running'||fallbackProblem(s,v,v.backup))return false;
 recordSwitch(v,v.temporary??mainModel(s,v),v.backup);
 v.temporary=v.backup;
 continueWork(s,v,v.backup);
 return true
}
function restored(s){
 const p=s.limited;
 if(p<0)return;
 s.limited=-1;s.resetTicks=0;
 updateWindow(s,p,0,100,'5h 00m',true);
 for(const v of s.list){
  if(options[v.temporary??mainModel(s,v)].p!==p)continue;
  if(v.pending){
   if(v.status==='Running')continueWork(s,v);
   else v.pending=false
  }
 }
}
function hitLimit(s){
 const v=current(s),p=options[choice(s)].p;
 s.limited=p;s.resetTicks=64;
 s.alerts=s.alerts.filter(a=>a.p!==p);
 s.notice='';s.compactTicks=0;s.limitTop=0;s.fromCompaction=null;
 s.overlay='';s.mode='chat';s.sub='';s.confirm=false;
 for(const u of s.list){
  if(options[u.temporary??mainModel(s,u)].p!==p||u.status!=='Running')continue;
  u.pending=true;u.transitionTicks=0;
  useBackup(s,u)
 }
}
function backupKey(s,k){
 const v=current(s),list=backupList(s),id=list[s.backupIndex];
 if(k==='Escape'){s.sub=s.sub==='backupConfirm'?'backup':'';return}
 if(s.sub==='backupConfirm'){
  if(k==='Enter'&&id>=0&&!fallbackProblem(s,v,id)){
   quickPref(s,'models.fallback',prefModels[id]);s.sub='';
   if(v.pending&&useBackup(s,v))s.overlay=''
  }
  return
 }
 if(k==='ArrowDown'||k==='ArrowUp')s.backupIndex=(s.backupIndex+(k==='ArrowDown'?1:-1)+list.length)%list.length;
 if(k.startsWith('backupPick:'))s.backupIndex=Number(k.slice(11));
 if(k==='Enter'){
  if(id===-1){quickPref(s,'models.fallback','Off');s.sub=''}
  else if(!fallbackProblem(s,v,id))s.sub='backupConfirm'
 }
}
const samples=['Give me a tour of this repository.','Show me how to run the tests.','Explain the latest changes.'];
const asciiMark=["           _", " ____ _ __(_) __ _", "|_  /| '__| |/ _` |", " / / | |  | | (_| |", "/___||_|  |_|\\__, |", "             |___/"];
const asciiRidge=["    .                +     .  .---.      *     .", "  *                          /=====\\          /\\", "               /\\      *     |-----|   .     /  \\", "     .   /\\   /  \\_/\\         '---'     /\\  / /\\ \\", "   /\\   /  \\_/ /\\    \\    /\\   _    /\\_/  \\/ /  \\ \\", "__/  \\_/ /\\  \\/  \\____\\__/  \\_/ \\__/  \\__/  /    \\_"];
function mountainText(put,phase){
 for(let y=0;y<6;y++){
   put(2,y,asciiMark[y],[23,3,35,36,37,38][y],1);
   [...asciiRidge[y]].forEach((c,x)=>{
     if(c===' ')return;
     const sun=y<4&&x>=28&&x<=36;
     const star='.*+'.includes(c);
     const color=sun?[5,23,24,25][y]:star?(c==='.'?2:c==='+'?5:1):[2,18,6,37,16,17][y];
     put(23+x,y,c,color,Number(sun||(!star&&y>=2)))
   })
 }
 if(phase>=0&&phase<16){
   for(let i=4;i>=0;i--){
     const x=6+phase-i;
     const row=x<13?0:1;
     const c=i===0?(phase===15?'.':'*'):i===1?'-':'.';
     put(23+x,row,c,[1,4,36,16,17][i],i===0?1:0)
   }
 }
}
const multiline=v=>prefValue(v,'composer.enter')==='Enter adds line';
const sendKey=v=>multiline(v)?'Ctrl+Enter':'Enter';
const sendLabel=v=>multiline(v)?'Ctrl+Enter':v.status==='Running'?'Queue Enter':'Send Enter';
const steerLabel=v=>multiline(v)?'Ctrl+G Steer':'Ctrl+Enter Steer';
function startScreen(s,cur,{put,right,band,hair,box,clip,button}){
 const rich=s.scene==='horizon'&&!s.min;
 const recents=s.list.filter(v=>v.turns.length).slice(0,3),has=recents.length>0;
 const step=24,f=s.focus,typing=f<0;
 const c=typing?mint:rule;
 if(rich){
  // Six reserved rows for the original concept art.
  for(let row=0;row<6;row++)band(row,2,72,base,s.graphics===false||apStyle(s).mono||apGet(s,'glyphs')==='ASCII'?'asciiSky':'skyline');
  if(s.graphics===false||apStyle(s).mono||apGet(s,'glyphs')==='ASCII')mountainText(put,s.starPhase);
  hair(6);
 }else{
  put(2,1,'✻ zrig',mint,1);put(11,1,'Zestful Agents',dim);
  right(1,'New session',sky,1);
 }
 const y=rich?7:3;
 if(!rich)hair(2);
 put(2,y,cur.root,fg,1);put(16,y,' '+clip(cur.ref,22),purple);put(43,y,s.identity,sky,1);right(y,'$0.00 est.',dim,0,null,'F6');
 if(rich)hair(8);
 const top=rich?10:6,dy=rich?2:3;
 if(!s.provider){
  if(s.focus>=0)obPickDraw(s,top,{put,band,right});else put(3,top,'Draft a prompt · Tab to connect before sending',dim);
 }else{
 put(2,top,has?'Recent sessions':'Try a prompt',fg,1);
 right(top,has?'F3 History ▸':'Tab Choose',has?sky:dim,0,null,has?'F3':'Tab');
 const notes=['Find the entry points and key modules.','Get the commands for this workspace.','Review the most recent edits.'];
 const items=has?recents:cur.draft?[]:obPrompts(s);
 items.forEach((v,i)=>{
  const r=top+2+dy*i,on=f===i,id='start:'+i,running=has&&v.status==='Running';
  band(r,2,72,on?sea:base,id);
  put(2,r,on?'❯':' ',sky,1);
  put(4,r,has?running?s.min?'›':spinner[(s.t+i)%10]:'✓':'›',running?sky:mint,1);
  put(7,r,clip(has?v.title:v,39),on?sky:fg,on);
  if(has){
   put(48,r,running?'Running':'Saved',running?sky:dim);if(v.draft)put(58,r,'Draft',purple);
   right(r,v.age+' ',dim);
  }else if(on)right(r,'Enter Insert ',sky,1);
  if(!rich&&!(s.restricted||s.onboard?.empty)){band(r+1,2,72,on?sea:base,id);put(7,r+1,clip(has?v.turns.at(-1)[1]:notes[i],65),dim)}
 });
 }
 if(!s.min){for(let i=0;i<10;i++)put(2+i,18,blocks[Math.round(3.5+3.3*Math.sin(i*.71+step*.39))],mint)}
 if(!s.provider){
   put(s.min?2:14,18,typing?'Draft only':s.setup>=0?'Connect':'Select provider',typing?dim:mint,1);
   right(18,typing?'Tab Choose provider    / Commands':s.setup>=0?'Enter Continue    Esc Back':'↑ ↓ Choose    Enter Select    Esc Draft',dim,0,null,typing?'Tab':'Escape')
 }else if(s.provider&&typing&&!has){
   put(s.min?2:14,18,'Ready',mint,1);right(18,accounts[options[choice(s)].p].join(' · '),dim,0,null,'F7');
 }else{
 put(s.min?2:14,18,typing?'Ready':has?'Resume session':'Choose prompt',mint,1);
 if(typing){right(18,has?'Tab Choose session':'F1 Help',dim,0,null,has?'Tab':'F1',60);right(18,'/ Commands',dim,0,null,'/')}
 else right(18,'↑ ↓ Choose    Enter '+(has?'Resume':'Insert')+'    Esc Back',dim);
 }
 attachmentStrip(s,cur,17,{band,put,right,clip})
 if(s.min){hair(19);hair(22)}else box(19,22,c,typing?pine:navy);
 band(20,3,70,s.min?base:typing?pine:navy,'draft');
 const off=Math.max(0,cur.cursor-44);
 put(4,20,'❯',c,1);put(6,20,cur.draft.slice(off,off+46)||' Ask zrig…',cur.draft?fg:dim);
 if(typing)put(6+cur.cursor-off,20,cur.draft[cur.cursor]||' ',base,0,mint);
 if(s.provider)button(59,20,multiline(cur)?'Ctrl+Enter':'Send Enter',typing?sendKey(cur):'draft',!!cur.draft&&typing,mint);
 else if(typing)button(56,20,'Choose Enter','choose',false,sky);
 else put(57,20,cur.draft?'Draft saved':'',dim);
 put(5,21,'◆',mint);put(7,21,(s.provider?options[choice(s)].name:'Provider')+' ▾',fg,1,null,'F7');put(23,21,s.provider?effort(s,choice(s))+' ▾':'',purple,1,null,'effort');put(32,21,'◇ '+permissions[cur.permission||0]+' ▾',amber,0,null,'permission');
 put(48,21,'░░░░░░░░',rule,0,null,'F6');put(58,21,'0% context ▾',dim,0,null,'F6')
}

// Scripted local workspace. Each session owns its draft, run and pending request.
const permissions=['Ask to edit','Plan','Auto'];

const home=s=>!current(s).turns.length&&current(s).taskAt===undefined;
const lab=s=>s.active===1||!!current(s)?.job;
const cleanText=t=>t.replace(/[\r\n\t]/g,' ').replace(/[^ -~]/g,'?');

// Only submitted text and its kind belong in recall. Never store session objects,
// attachments, drafts, or responses here. Collapse duplicates before filtering.
const recalled=s=>s.recall?.items[s.recall.index];
function appendInput(list,item){
 const last=list.at(-1);
 if(last?.text===item.text&&last.command===item.command)return last;
 list.push(item);return item
}
function readRecall(store,key){
 const raw=store.getItem(key);
 const data=raw==null?{enabled:true,entries:[]}:JSON.parse(raw);
 if(typeof data?.enabled!=='boolean'||!Array.isArray(data.entries)||
  !data.entries.every(e=>typeof e?.command==='boolean'&&typeof e.text==='string'&&e.text.length>0))
  throw Error('Invalid input history');
 // Legacy files have no ids. Assign them chronologically on first edit.
 const entries=data.entries.map(({text,command,id},i)=>({text,command,id:id??i+1}));
 if(entries.some((e,i)=>!Number.isSafeInteger(e.id)||e.id<1||i&&entries[i-1].id>=e.id))
  throw Error('Invalid input ids');
 const next=Math.max(entries.at(-1)?.id+1||1,Number.isSafeInteger(data.next)?data.next:1);
 return {enabled:data.enabled,entries,next,noSamples:!!data.noSamples,
  hidden:Array.isArray(data.hidden)?data.hidden.filter(Number.isSafeInteger):[]}
}
function storageFailure(s,repo){
 repo.saving=false;repo.unavailable=true;
 s.storageWarning='Storage unavailable · Using memory for this run'
}
function saveRecall(s,repo,enabled,item){
 if(repo.unavailable)return false;
 try{
  if(s.store){
   // Re-read the saved list rather than flushing live history. Never backfill
   // fixtures, drafts, or anything submitted while saving was disabled.
   const data=readRecall(s.store,repo.storageKey);
   if(item){
    if(!data.enabled){repo.saving=false;return false}
    const saved=appendInput(data.entries,{text:item.text,command:item.command});
    if(saved.id==null)saved.id=data.next++;
    item.id=saved.id
   }else data.enabled=enabled;
   s.store.setItem(repo.storageKey,JSON.stringify(data))
  }
  repo.saving=enabled;
  return true
 }catch{storageFailure(s,repo);return false}
}
function remember(s,v,text,command=false){
 if(!text)return;
 const repo=repository(s,v),item={text,command};
 if(s.seeding)item.sample=repo.inputs.length;
 const live=appendInput(repo.inputs,item);
 if(!s.seeding&&repo.saving)saveRecall(s,repo,true,live)
}
// A history edit changes just the selected saved occurrence. Never serialize
// the live list (it may include private inputs), or any Undo state.
function editHistory(s,repo,action,item){
 if(!s.store||item&&item.id==null&&item.sample==null)return true;
 if(repo.unavailable)return false;
 try{
  const data=readRecall(s.store,repo.storageKey);
  if(action==='clear'){
   data.entries=[];data.noSamples=true;data.hidden=[]
  }else{
   if(item.sample!=null){
    data.hidden=data.hidden.filter(i=>i!==item.sample);
    if(action==='delete')data.hidden.push(item.sample)
   }
   if(item.id!=null){
    const i=data.entries.findIndex(e=>e.id===item.id);
    if(action==='delete'){
     if(i<0||data.entries[i].text!==item.text||data.entries[i].command!==item.command)return false;
     data.entries.splice(i,1)
    }else{
     if(i>=0)return false;
     const next=data.entries.findIndex(e=>e.id>item.id);
     data.entries.splice(next<0?data.entries.length:next,0,{text:item.text,command:item.command,id:item.id})
    }
   }
  }
  s.store.setItem(repo.storageKey,JSON.stringify(data));return true
 }catch{return false}
}
function pendingRemoval(s,repo){
 const last=s.inputUndos.at(-1);
 return last?.repo===repo&&last.until>Date.now()?last:null
}
const registered=(s,id)=>({name:options[id].name,account:accounts[options[id].p][1],plan:accounts[options[id].p][2]});
function newRecord(s,source=current(s)){
 const id=1+Math.max(6,...s.list.map(v=>v.id));
 const v={id,title:'New session',root:source?.root??defaultRoot,ref:source?.ref??'main',cost:'0.00',status:'New',age:'now',pct:0,turns:[],cursor:0,draft:'',queue:[]};
 s.list.push(v);return v
}
function workState(s){
 const w={};
 for(const name of ['passed','pace','stage','streaming','halts','agent','tops','offsets','worker','older','detail','demoTurn','targetStop']){
  w[name]=s[name];
  Object.defineProperty(s,name,{configurable:true,get(){const v=current(s);return (v?.work||w)[name]},set(x){const v=current(s);(v?.work||w)[name]=x}})
 }
 for(const v of s.list)if(v.id!==1&&v.status==='Running')v.status='Saved'
}
function startJob(s,v,text,files=[]){
 if(s.restricted||s.onboard?.chatOnly){setDraft(v,text||'');obOpen(s,s.restricted?'trust':'accounts');return false}
 initConversation(s,v);
 text=cxBegin(s,v,text,files);if(text===null)return false;
 if(!exPermit(s,v,text))return false;
 beginTurn(s,v);
 const q=text||'Review the attached files.';
 delete v.rtRun;if(!rtStart(s,v,q,files))return false;
 if(!v.turns.length){
  const title=flatText(q.trimStart().split(/\r?\n/,1)[0]);
  v.title=title.startsWith('Fix CSV exports')?'Fix CSV exports':title.length>40?title.slice(0,39).trimEnd()+'…':title
 }
 const tour=/tour|explain|entry point|readme|how (do|to)|summari[sz]e/i.test(q);
 const kind=tour?'tour':/^(test|run|check|verify|review)\b/i.test(q)?'test':'fix';
 const action=/startup crash/i.test(q)?'startup':v.permission===1?'plan':kind;
 v.work={passed:0,pace:0,stage:0,streaming:false,halts:{},agent:0,tops:[],offsets:[],worker:0,older:false,detail:0,demoTurn:false,targetStop:null};
 v.job={roles:['test','review'].map(role=>{const m=prefValue(v,'subagents.'+role);return m==='Inherit'?options[choice(s)].name:m}),concurrency:prefValue(v,'subagents.concurrency'),kind:action,turn:v.turns.length+1,clock:0,files,steers:[],state:'running',answer:'',approval:'',fail:false};
 if(v.rtRun){
  v.job.routed=rtModels[v.rtRun.pick.id];
  const explore=rtPlan(s,'Explorer',Math.min(12,Math.max(1,Math.ceil(v.pct||1))));
  if(rtProfile(v)!=='Single model'){rtRecord(s,explore);v.job.explorer=explore.pick?rtModels[explore.pick.id]:'Skipped'}
  v.job.roles=['Tester','Reviewer'].map(role=>{const pick=rtPlan(s,role,3).pick;return pick?rtModels[pick.id]:'Paused'})
 }else if(rtProfile(v)==='Single model')v.job.roles=['test','review'].map(role=>prefSource(v,'subagents.'+role)==='base'?options[choice(s)].name:v.job.roles[role==='test'?0:1]);
 (v.runs??={})[v.job.turn]=v.job;
 if(!repository(s,v).saving)v.cxPrivate=true;const task=cxTask(v);delete v.cxResumed;if(!task.turns.length)task.name=flatText(q).slice(0,38);task.turns.push(v.turns.length);
 pfStart(s,v,task);exStarted(s,v,task);v.turns.push([q,action==='startup'?'I’ll trace the application startup path.':'I’ll inspect the export code and its tests.']);
 v.status='Running';v.age='now';v.pct=(v.pct||0)+1+Math.ceil(attachmentTokens(files)/1000);
 v.cost=(Number(v.cost)+.01).toFixed(2);
 v.steer='';v.steering=[];v.held=false;v.delay=0;
 s.list.splice(s.list.indexOf(v),1);s.list.unshift(v);
 s.notice='';s.focus=-1;s.mode='chat';s.overlay='';s.query='';s.index=0;s.turn=v.turns.length-1;
 s.scroll=0;s.openRow=-1;s.follow=true;s.returnPanel=null;
 kbTurn(s,v,text);
 if(s.onboard?.tips&&!s.onboard.seen?.includes('queue')){
  (s.onboard.seen??=[]).push('queue');s.onboard.hint='Enter queues · Ctrl+Enter steers';s.onboard.ttl=40;obSave(s)
 }
 if(v.pct>options[choice(s)].cap*prefValue(v,'context.warning')/100&&policyFor(v)===0){
  if(cxPref(v,'cleanup'))cxCleanup(s);
  if(v.pct>options[choice(s)].cap*prefValue(v,'context.warning')/100){v.cxPending={ticks:12,trigger:'Auto'};s.notice='Compacting · /cancelcompact'}
 }
 if(task.auto&&task.turns.length===1)s.notice='Automatic fresh task · /tasks to restore';
 return true
}
function requestFocus(s,type){
 s.mobileRevision=(s.mobileRevision||0)+1;
 s.waiting=type;s.pick=-1;s.details=false;s.reply='';
 if(current(s).job)current(s).job.request=type
}
function finishWork(s,v,answer,stoppedByUser=false){
 const j=v.job;
 if(j){
  j.request='';if(stoppedByUser){if(!s.stage)s.halts[0]||='Stopped';s.halts[1]||='Stopped'}
  j.state=stoppedByUser?'stopped':'done';j.final=answer;
  v.turns[j.turn-1][1]=answer;pfFinish(s,v,j);exFinished(v,j);
  if(!stoppedByUser){v.pct=Math.round((v.pct||0)+3);v.cost=(Number(v.cost)+.07).toFixed(2)}
 }else if(v.turns.length)v.turns.at(-1)[1]=answer;
 s.streaming=false;s.stage=2;v.status='Saved';s.waiting='';s.targetStop=null;
 v.held=stoppedByUser&&v.queue.length>0;v.delay=!v.held&&v.queue.length?8:0;if(v===current(s)){cxSave(s);if(!stoppedByUser&&rtPref(v,'evaluate'))rtConsult(s,'Evaluator','Verify the requested outcome',true);if(j?.fail)rtFailure(s)}
}
function tickRun(s,v){
 if(v.ex?.hold)return;
 if(v.cxPending||s.onboard?.expired||s.restricted||s.onboard?.broken)return;
 if(v.ext?.pending||s.policyHold||cagePaused(v)||v.pending||stopped(s)||s.waiting||v.job?.request||s.targetStop!==null||['approve','ask'].includes(s.overlay)&&s.active===s.front)return;
 if(v.delay&&!--v.delay&&v.queue.length&&!v.held){
  if(s.active!==s.front||s.overlay||s.mode!=='chat'||s.confirm){v.delay=1;return}
  startJob(s,v,v.queue.shift(),v.queueFiles?.shift());return
 }
 const j=v.job;
 if(!j||j.state!=='running')return;
 if(j.kind==='fix'&&j.approval&&!j.editApplied&&!/denied/i.test(j.approval)){
  const r=v.proofs?.[j.taskId],rule=ruleFor(s,v,s.identity,'Edit',editPath);
  if(rule[0]==='Blocked'||(j.automatic&&rule[0]!=='Allowed')){
   journal(s,v,s.identity,'Edit',editPath,'Blocked',rule[1],'Edit permission changed before dispatch.');
   finishWork(s,v,'Edit blocked. Review permissions.',true);return
  }
  if(r){pfLog(r,'Dispatch','Edit · '+editPath,'Started');pfEdit(r)}
  j.editApplied=true
 }
 const t=++j.clock;
 if(j.kind==='startup'){
  if(t===1)decide(s,v,'Explore','Find startup entry points');
  if(t===8){decide(s,v,'Read','src/main.rs');v.turns[j.turn-1][1]='Checking configuration initialization.'}
  if(t>=30)finishWork(s,v,'The demo crashes on an empty configuration. No files changed.');
  return
 }
 if(t===1)decide(s,v,'Explore','Find export writers');
 if(t===8)decide(s,v,'Read',editPath);
 if(t===16&&j.kind==='fix')decide(s,v,'Run','cargo test csv_quoted_name');
 if(t===36){
  if(v.rtRun)j.roles=['Tester','Reviewer'].map(role=>{const plan=rtPlan(s,role,3);rtRecord(s,plan);return plan.pick?rtModels[plan.pick.id]:'Paused'});
  decide(s,v,'Run',j.offline?'cargo test --offline':'cargo test --test export','Test');
  if(j.concurrency!==1)decide(s,v,'Read',editPath,'Review');
  if(!j.offline){
   decide(s,v,'Run','cargo fmt --check');decide(s,v,'Run','git diff --stat')
  }
 }
 if(t===10&&!j.offline)v.turns[j.turn-1][1]='I found the CSV writer and its regression tests.';
 if(t===20&&['plan','tour'].includes(j.kind)){
  finishWork(s,v,j.kind==='plan'?'Plan: quote CSV fields and add a regression test. No edits.':'CSV export uses src/report/csv.rs. Run cargo test --test export.');return
 }
 if(t===24&&j.kind==='fix'&&!j.approval){
  const ev=decide(s,v,'Edit',editPath);
  if(ev.result==='Allowed'){j.approval=v.permission===2?'Auto edit':'Session permission';j.automatic=true}
  else if(ev.result==='Ask'){requestFocus(s,'approve');return}
  else{finishWork(s,v,'Edit blocked. Review the sandbox rules.',true);return}
 }
 if(t===32&&!j.offline)v.turns[j.turn-1][1]=j.kind==='fix'?'I updated the CSV writer. Checking both formats.':'I’m checking CSV and JSON on the Linux runner.';
 if(t>=36&&!s.halts[0])s.passed=Math.min(24,Math.floor((t-36)/3));
 if(t===108&&j.concurrency===1)decide(s,v,'Read',editPath,'Review');
 if(t>=108)s.stage=1;
 if(t>=124||s.halts[0]&&s.halts[1]){
   const result=s.halts[0]?'Test run stopped.':j.fail?'23 passed · 1 failed. See csv_quoted_name in F5.':'All 24 export tests passed.';
   finishWork(s,v,result+(s.halts[1]?' Review stopped.':j.fail?'':' Column order is unchanged.'))
 }
}
function replyToRequest(s,ask,answer){
 const v=current(s),j=v.job;
 if(ask){if(j)j.answer=answer.replace(/^Answer · /,'')}
 else{
  recordApproval(s,v,answer);
  if(j){j.approval=answer.replace(/^zcage · /,'')}
  if(s.pick===1&&j?.state==='running')finishWork(s,v,'Edit denied. No changes were made.')
 }
 if(j)j.request='';
 (v.receipts??=[]).push({turn:v.turns.length,text:answer})
}
function evidence(s){
 const v=current(s),j=v.job;if(!j)return [];
 if(j.kind==='startup')return [['Explore','Find startup entry points','3 matches','12ms',['src/main.rs:12','src/config.rs:23','tests/startup.rs:44']],...(j.clock<8?[]:[['Read','src/main.rs','48 lines','7ms',['12   let config = load_config().unwrap();']]])];
 const rows=[['Explore','Find export writers','46 matches','12ms',['zexplore refs write_record','src/report/csv.rs:71','src/report/json.rs:36','tests/export.rs:42']]];
 if(j.clock>=8)rows.push(['Read','src/report/csv.rs','56 lines','8ms',['69   for row in rows {','70       let field = &row.name;', '71       writer.write(field)?;','72   }']]);
 if(j.clock>=16&&j.kind==='fix')rows.push(['Test','Reproduce quoted name',s.stage===2&&!j.fail&&s.passed===24?'Retried':'Failed','1.8s',['cargo test csv_quoted_name','Expected 3 columns. Received 4.','A comma in "Walker, Alex" split the name.']]);
 if(j.editApplied)rows.push(['Edit','src/report/csv.rs','+2 −1','45ms',['@@ 68  write_record','- writer.write(field)?;','+ let escaped = quote_csv(field);','+ writer.write(&escaped)?;','', 'Only the CSV field encoding changed.']]);
 if(j.clock>=36){
  rows.push(['Test','Run export tests',s.halts[0]?'Stopped':s.stage?j.fail?'1 failed':'24 passed':s.passed+' / 24',s.stage?'9.0s':((j.clock-36)/8).toFixed(1)+'s',[j.offline?'cargo test --offline':'cargo test --test export',...commandRows(s)[0].lines.slice(-4),'F5 opens the full test log.']]);
  if(j.concurrency!==1||s.stage)rows.push(['Review','Check column order',s.halts[1]?'Stopped':s.stage===2?'Done':'Running',s.stage===2?'11.0s':((j.clock-36)/8).toFixed(1)+'s',['Compare CSV and JSON columns','id, name, region','No ordering changes.']])
 }
 return rows
}

// Each simulated zrig owns its own repository maps, sessions and live input.
// Switching the workshop view never switches identities via F2 or F4.
function session(store){
 const agents=new Map();
 let memory='';
 const kbData=new Map();
 const mem={knowledge:{read:k=>kbData.get(k)||'',write:(k,t)=>kbData.set(k,t)},paths:['Workshop memory'],read:k=>k==='user'?memory:'',write:t=>{memory=t}};
 function open(id){
  if(!agents.has(id))agents.set(id,agentSession(id,store,mem));
  return agents.get(id)
 }
 let active=open('rig-lead');
 function key(k){
  const before=active.state;
  if(before.prefix&&['.',','].includes(k)){
   before.prefix=false;const to=apGet(before,k==='.'?'period':'comma');
   if(to==='Off')return;
   if(to==='Appearance'){apOpen(before,'theme');return}
   k=to
  }
  if(apKey(before,k))return;
  if(before.overlay==='approve'&&(apStyle(before).linear||before.apSmall)&&/^[123]$/.test(k)){
   if(k!=='3'||before.details)before.pick=+k-1;return
  }
  if(k==='switchAgent'||(before.prefix&&/^[aA]$/.test(k))){
   before.prefix=false;before.recall=null;
   active=open(before.identity==='rig-lead'?'rig-review':'rig-lead');
   // Presentation belongs to the workshop window.
   for(const setting of ['min','graphics','screenCols','screenRows'])active.state[setting]=before[setting];
   const target=active.state;
   if(target.config.docs.user.text!==before.config.docs.user.text&&target.config.docs.user.text===readSource(target,'user'))return;
   target.config.docs.user=before.config.docs.user;
   for(const x of target.list)if(x.settings)for(const d of prefs)if(d.key.startsWith('appearance.')){
    const val=current(before).settings.user[d.key];
    if(val===undefined)delete x.settings.user[d.key];else x.settings.user[d.key]=val
   }
   setRuntimePrefs(target,current(target),'appearance.animation');
   return
  }
  if(k==='restart'||k==='reset'){
   agents.clear();agents.set(before.identity,active)
  }
  const old=current(before),original=before.config.docs;const oldUser=original.user;
  if(k==='steerNow')k='rawSteer';
  else if(!before.overlay&&!before.confirm&&!before.recall&&!before.prefix&&before.mode==='chat'&&before.provider&&before.focus<0&&before.gate==='open'&&prefValue(old,'composer.enter')==='Enter adds line'){
   if(k==='Enter')k='newline';else if(k==='Ctrl+Enter')k='Enter'
  }
  draftEvent(before,active.key,k==='rawSteer'?'Ctrl+Enter':k);
  // New sessions see saved defaults. Only policy reaches conversations
  // already open in other workshop agents.
  const docs=before.config.docs;
  if(!before.config.errors.length&&(oldUser!==docs.user||original!==docs)){
   for(const other of agents.values()){
    const state=other.state;if(state===before||state.gate!=='open')continue;
    if(original===docs){state.config.docs.user=docs.user;continue}
    state.config={...before.config,docs:{...docs}};
    state.policyHold=before.policyHold;applyPrefPolicy(state)
   }
  }
  const next=current(before);
  if(next?.ex?.record&&!before.seeding)lcSave(before,next);
  if(next?.cx&&!before.seeding&&!['restart','reset'].includes(k))cxSave(before);
  if(next&&next!==old){
   if(!next.settings&&before.config.pending==null&&readSource(before,'user')!==before.config.docs.user.text)prefWatch(before);
   if(!next.settings)initConversation(before,next);
   else setRuntimePrefs(before,next,null)
  }
 }
 return {get state(){return active.state},key,grid:()=>apGrid(active.state,active.grid()),
  watch(){for(const agent of agents.values())prefWatch(agent.state)},
  needsTick(test){for(const agent of agents.values())if(test(agent.state))return true;return false},
  advance(){for(const agent of agents.values())agent.advance()}}
}
function agentSession(identity,store,memoryPrefs){
 const s={identity,store,memoryPrefs,seeding:true,storageWarning:"",toolIndex:0,toolTop:0,toolType:0,list:records(),active:1,prev:2,mode:'chat',demo:false,loud:false,unified:true,find:false,slash:false,term:'',overlay:'',model:0,choice:0,agent:0,more:0,min:false,t:0,index:1,query:'',turn:1,confirm:false};
 s.resetTicks=0;s.backupIndex=0;s.alerts=[];s.recall=null;s.inputSearch=null;s.inputUndos=[];s.clearError=false;s.editor=null;s.picker=null;s.indexOff=false;
 s.quota={
  0:[{left:38,reset:'1h 12m'},{left:62,reset:'4d 06h'}],
  2:[{left:80,reset:'3h 08m'},{left:3,reset:'2d 11h',warned:2}]
 };
 Object.assign(s,{framed:true,saved:{},global:0,repositories:new Map(),limited:-1,paused:false,scope:0,notice:''});
 Object.assign(s.list[1],{pct:148});
 Object.assign(s.list[3],{pct:46,override:1,draft:'Verify on a second device.',cursor:26,turns:[['Trace the iOS replay cursor.','zexplore found 46 matches. I checked two call sites.'],['What happened?','iOS saves the cursor before applying the replay batch.']]});
 Object.assign(s.list[1],{title:'Fix report exports',ref:'fix/export',status:'Running',age:'now',pct:58,draft:'Check the Windows build too.',cursor:28,turns:[
 ['Fix quoting in exported reports.','A comma in a name adds an extra CSV column.'],
 ['Can you reproduce it with a test?','export::csv_quoted_name failed on "Walker, Alex". I fixed the CSV writer and added three regression cases.'],
 ['Check both formats before we merge. Use the Linux runner and keep the original column order.','I started the CSV and JSON tests on Linux. A reviewer is comparing the column order with the last release.']]});
 exampleHistory(current(s));s.fromCompaction=null;s.event=0;s.summaryTop=0;
 s.older=false;s.demoTurn=false;s.halts={};s.targetStop=null;s.worker=0;s.stage=0;s.detail=0;s.overlay='more';s.returnPanel=null;s.missing=false;s.limitTop=0;s.extraWindows=false;s.compactTicks=0;s.defaultOutput='A';s.output='A';s.backOutput='';s.streaming=false;s.passed=18;s.pace=0;s.logFind=null;s.tops=[];s.wrap=true;s.offsets=[];s.mode='chat';s.path=0;s.sub='';s.tab=0;s.option=0;s.requests={};
 for(const [name,initial] of Object.entries({waiting:'',pick:-1,details:false,reply:''})){
  Object.defineProperty(s,name,{
   get(){return s.requests[s.active]?.[name]??initial},
   set(value){(s.requests[s.active]??={})[name]=value}
  })
 }
 function launchHome(first=false){
  if(first)prefsIO(s).trusted=false;
  s.first=first;s.exited=false;s.scene='horizon';s.gate=first?'ask':'open';s.trustHelp=false;s.hint=false;
  s.restricted=false;s.onboard=undefined;s.ob=undefined;s.setup=-1;s.focus=-1;s.detected=true;s.starPhase=-1;s.scroll=0;s.openRow=-1;
  s.provider=first?null:registered(s,s.global);
  if(first){s.list=[];s.requests={};s.repositories.clear();s.global=0;s.limited=-1}
  const empty=s.list.find(v=>!v.turns.length&&!v.draft&&!v.files?.length)||newRecord(s,null);
  s.overlay='';s.mode='chat';s.confirm=false;s.query='';s.fromCompaction=null;
  s.prev=s.list.find(x=>x.turns.length)?.id??empty.id;s.active=empty.id;initPrefs(s);
  const defaults=prefLayers(s,empty);
  if(prefValue({settings:defaults},'sessions.drafts'))restoreDrafts(s);else s.scratch={};
  loadModes(s);
  if(current(s)===empty&&!empty.draft&&!empty.files?.length&&s.modes.items[empty.id]){
   empty.title='Recovered session '+empty.id;s.active=newRecord(s,null).id
  }
  initConversation(s,current(s));
  if(!first&&prefValue(current(s),'sessions.start')==='Continue'&&!s.store?.skipContinue&&!current(s).draft&&!current(s).files?.length){
   const next=s.list.find(x=>x.id===s.continueId)||s.list.find(x=>x.turns.length);
   if(next){s.active=next.id;initConversation(s,next)}
  }
  choose(s.list.indexOf(current(s)));
  s.notice='';s.returnPanel=null
 }
 function go(v){
  if(!v)return;
  if(['ask','approve'].includes(s.overlay))s.waiting=s.overlay;
  if(['ask','approve'].includes(s.returnPanel?.overlay))s.waiting=s.returnPanel.overlay;
  s.overlay='';s.fromCompaction=null;s.returnPanel=null;s.focus=-1;s.scroll=0;s.openRow=-1;s.setup=-1;resume(v)}
 function workshop(k){
  const v=current(s);
  if(k==='style'){if(s.gate==='open')quickPref(s,'appearance.style',s.min?'Pulse':'Minimal','user');else s.min=!s.min;return true}
  if(k==='ascii'){quickPref(s,'appearance.glyphs',s.graphics===false?'Auto':'ASCII','user');return true}
  if(k==='firstRun'||k==='configured'||k==='manualSetup'){
   launchHome(true);if(k==='configured')s.provider=registered(s,0);if(k==='manualSetup')s.detected=false;return true
  }
  if(k==='restart'||k==='reset'){
   const min=s.min,g=s.graphics;Object.assign(s,agentSession(identity,store,memoryPrefs).state);s.min=min;s.graphics=g;return true
  }
  if(s.gate!=='open'){
   if(s.gate==='exit')return true;
   if(k==='F1'||k==='Escape'&&s.trustHelp)s.trustHelp=!s.trustHelp;
   else if(!s.trustHelp){
    if(['N','n'].includes(k))s.gate='exit';
    if(['Y','y','trustNow','R','r','T','t'].includes(k))obTrust(s,k.toLowerCase()==='r'?'Restricted':k.toLowerCase()==='t'?'Session':'Repository')
    if(k==='Enter')s.hint=true
   }
   return true
  }
  if(!s.confirm&&s.provider&&['settings','config','set','exportprefs','configReload'].includes(k)){
   if(k==='settings')openSettings(s);
   else if(k==='set')openSettings(s);
   else configCommand(s,k==='exportprefs'?'export':k==='configReload'?'reload':'');
   return true
  }
  if(s.policyHold&&(['approvalDemo','example','networkDemo','cacheDemo','finishDemo','nextEvent','runHeld','phoneDemo','approve','questionDemo','streamDemo'].includes(k)||
    (k==='Enter'||k==='Ctrl+Enter')&&(!s.overlay&&s.mode==='chat'&&!s.confirm||s.overlay==='approve'))){
   configCommand(s,'reload');return true
  }
  if(['cageReduced','cageLost','cageRestore','cycleCage'].includes(k)){
   const next=k==='cycleCage'?(cageStatus(v)+1)%3:({cageReduced:1,cageLost:2,cageRestore:0})[k];
   cageChange(s,v,next);return true
  }
  if(k==='networkDemo'||k==='cacheDemo'){networkCase(s,v,k==='cacheDemo');return true}
  if(k==='Tab'&&s.waiting==='blocked'&&!s.overlay&&s.mode==='chat'){openPermissions(s,'need');return true}
  if(k.startsWith('whyBlocked:'))k='whyBlocked';
  if(['permission','decisions','exportaudit','whyBlocked'].includes(k)&&!s.confirm&&s.mode==='chat'&&(!s.overlay||['approve','ask','permission'].includes(s.overlay))){
   openPermissions(s,({decisions:'log',exportaudit:'export',whyBlocked:'record'})[k]||'mode');
   if(k==='whyBlocked'){const n=v.runs?.[v.turns.length-(s.scroll||0)]?.denial;if(n)s.perms.selected=n;else s.perms.page='log'}
   return true
  }
  if(s.overlay==='permission'&&!s.prefix)return permissionsKey(s,v,k);
  if(cagePaused(v)&&['finishDemo','nextEvent','example','runHeld','approvalDemo','phoneDemo','questionDemo','streamDemo','approve'].includes(k))return true;
  if(((v.permission===1||s.waiting==='blocked')&&['approvalDemo','approve'].includes(k))||(s.waiting==='blocked'&&k==='phoneDemo'))return true;
  if(s.overlay==='approve'&&k==='Enter'&&(cageStatus(v)||v.permission===1)&&s.pick!==1)return true;
  if(!s.overlay&&!s.confirm&&s.mode==='chat'&&cageStatus(v)&&['Enter','Ctrl+Enter'].includes(k)&&
    (cageStatus(v)===2||v.permission!==1)&&s.focus<0){
    openPermissions(s,'details');s.perms.stack.push('mode');return true
  }
  if(k==='exitApp'&&v.ex?.record&&(exActive(v.ex)||v.ex.hold||v.job?.state==='running')){exOpen(s);exSub(s,'Exit');return true}
  if(k==='exitApp'){s.gate='exit';s.exited=true;return true}
  if(k==='Tab'&&s.mode==='chat'&&!s.overlay&&!s.confirm&&!home(s)&&!s.waiting){openPermissions(s);return true}
  if(k==='newSession'||k==='homeDemo'){
   if(!s.provider)return true;
   const blank=k==='homeDemo'?s.list.find(x=>x.root===v.root&&!x.turns.length):null;
   go(blank||newRecord(s));return true
  }
  if(k==='continueDemo'){if(s.provider){go(s.list.find(x=>x.id===s.continueId)||s.list.find(x=>x.turns.length));cxLoad(s)}return true}
  if(k==='example'){
   if(!s.provider){s.focus=0;return true}
   let u=v;if(v.turns.length||v.draft||v.files?.length){u=newRecord(s);go(u)}
   const prompt='Fix CSV exports for names containing a comma.';
   remember(s,u,prompt);startJob(s,u,prompt);return true
  }
  if(k==='phoneDemo'&&v.ext?.pending)return true;
  if(k==='phoneDemo'){
   if(s.waiting||s.overlay==='approve'||s.overlay==='ask'){
    const ask=s.waiting==='ask'||s.overlay==='ask';s.pick=0;
    replyToRequest(s,ask,ask?'Client · iPhone':'Allowed once · iPhone');s.notice='Answered on iPhone';s.waiting='';s.overlay=''
   }
   return true
  }
  if(k==='failDemo'){if(v.job)v.job.fail=!v.job.fail;return true}
  if(k==='finishDemo'||k==='nextEvent'&&v.job){
   if(!s.waiting&&v.status==='Running'&&!v.pending&&!['approve','ask'].includes(s.overlay)){
    if(v.job){s.front=s.active;for(let n=0;n<150&&v.job.state==='running'&&!s.waiting;n++)tickRun(s,v)}
    else {s.passed=24;finishWork(s,v,'All 24 tests passed. Review flagged column order.')}
   }
   return true
  }
  if(k==='approvalDemo'||k==='questionDemo'){
   if(s.waiting||['approve','ask'].includes(s.overlay)||v.job?.request)return true;
   if(!s.provider)return true;
   if(home(s))startJob(s,v,'Check the export writer and report the results.');
   if(k==='approvalDemo')journal(s,v,s.identity,'Edit',editPath,'Ask','Demo · Manual review','Explicit simulated approval request.');
   go(v);requestFocus(s,k==='approvalDemo'?'approve':'ask');return true
  }
  if(k==='toggleIndex'){if(!quickPref(s,'tools.index',s.indexOff))return true;s.fileIndex=0;s.fileNote='';s.notice=s.indexOff?'Filesystem fallback':'zexplore index enabled';return true}
  if(k==='changeFile'){changeFixture(s);return true}
  if(k.startsWith('importFiles:')){importFiles(s,JSON.parse(k.slice(12)));return true}
  if(k==='attachments'&&v.files?.length){openFiles(s,'attachments');return true}
  if(s.overlay==='files'){
   if(k==='removeFile'){v.files=v.files?.slice(0,-1);return true}
   return pickerKey(s,k,key)
  }
  if(s.overlay==='evidence'){
   if(/^F(?:[1-9]|10)$/.test(k)||k==='prefix')return false;
   if(k==='Escape'||k==='Enter'){s.overlay='';return true}
   const count=evidence(s).length;
   if(['ArrowUp','ArrowDown','ArrowRight','ArrowLeft'].includes(k))
    s.opIndex=count?(s.opIndex+(['ArrowDown','ArrowRight'].includes(k)?1:-1)+count)%count:0;
   return true
  }
  if(s.overlay||s.confirm||s.mode!=='chat'||s.prefix)return false;
  if(k.length===1||k==='Backspace'||k.startsWith('write:'))s.openRow=-1;
  if(k==='draft'){s.focus=-1;return true}
  if(!s.provider&&['commandsDemo','pluginDemo','slashDemo','fallbackDemo','effort','meter','limit','pressureDemo','workersDemo','outputDemo'].includes(k))return true;
  if(k==='prefix'&&!s.provider){s.focus=0;return true}
  if(k==='filesDemo'||k==='@'&&(v.cursor===0||/\s/.test(v.draft[v.cursor-1]))){openFiles(s);return true}
  if(k==='removeFile'||k==='Backspace'&&!v.draft&&v.files?.length){v.files=v.files?.slice(0,-1);return true}
  if(k==='write:@'){openFiles(s);return true}
  if(k.startsWith('write:/')&&!v.draft&&s.provider){
   key('/');if(k.length>7)key('filter:'+k.slice(7));return true
  }
  if(home(s)){
   if(!s.provider){
    const a=obState(s),ids=obChoices(s);
    if(k==='F7'){s.focus=0;return true}
    if(k==='Tab'){s.focus=0;return true}
    if(k.startsWith('provider:')){s.focus=+k.slice(9);k='Enter'}
    if(k==='Enter'||k==='Ctrl+Enter'){if(s.focus<0)s.focus=0;else if(ids[s.focus]!=null)obPick(s,ids[s.focus]);return true}
    if(k==='Escape'){if(!a.filter)s.focus=-1;a.filter='';return true}
    if(k==='ArrowUp'||k==='ArrowDown'){s.focus=(s.focus<0?0:(s.focus+ids.length+(k==='ArrowDown'?1:-1))%(ids.length||1));return true}
    if(s.focus>=0&&(k==='Backspace'||/^[a-z ]$/i.test(k))){a.filter=k==='Backspace'?a.filter.slice(0,-1):(a.filter+k).slice(0,20);s.focus=0;return true}
   }
   const recent=s.list.filter(x=>x.turns.length).slice(0,3),n=s.provider&&recent.length?recent.length:3;
   if(k==='Tab'){s.focus=s.focus<0?0:-1;return true}
   if(k==='ArrowUp'||k==='ArrowDown'){s.focus=s.focus<0?(k==='ArrowUp'?n-1:0):(s.focus+(k==='ArrowDown'?1:n-1))%n;return true}
   if(k.startsWith('start:')){s.focus=+k.slice(6);k='Enter'}
   if(k==='Enter'&&s.focus>=0){
    if(recent.length)go(recent[s.focus]);else{setDraft(v,(v.draft.trimEnd()+' '+obPrompts(s)[s.focus]).trimStart());s.focus=-1}
    return true
   }
   if(k==='Escape'){s.focus=-1;return true}
   if(k.length===1||k.startsWith('write:')||k==='Backspace')s.focus=-1
  }
  if(k==='Escape'&&s.openRow>=0){s.openRow=-1;return true}
  if(k.startsWith('evidence:')||k==='inspectDemo'||k==='Enter'&&s.openRow>=0){
   if(!evidence(s).length)s.notice='No operations in this turn';
   if(evidence(s).length){
    s.opIndex=k.startsWith('evidence:')?+k.slice(9):s.openRow>=0?s.openRow:evidence(s).length-1;
    s.overlay='evidence'
   }
   return true
  }
  if((k==='ArrowUp'||k==='ArrowDown')&&evidence(s).length){
   const n=evidence(s).length;s.openRow=s.openRow<0?(k==='ArrowUp'?n-1:0):(s.openRow+(k==='ArrowUp'?n-1:1))%n;return true
  }
  if(k==='PageUp'||k==='PageDown'||k==='End'&&!home(s)&&!v.draft){
   s.scroll=k==='End'?0:Math.max(0,Math.min(v.turns.length-1,(s.scroll||0)+(k==='PageUp'?1:-1)));s.openRow=-1;return true
  }
  if(k==='End'){v.cursor=v.draft.length;return true}
  if(k==='Escape'&&s.scroll){s.scroll=0;return true}
  if(k==='editQueue'&&v.queue.length){
   const old=v.draft,files=v.files;
   setDraft(v,v.queue.shift());v.files=v.queueFiles?.shift()||[];
   if(old||files?.length){v.queue.unshift(old);(v.queueFiles??=[]).unshift(files||[])}
   v.delay=0;v.held=!!v.queue.length;return true
  }
  if(k==='runHeld'&&v.held&&v.queue.length){startJob(s,v,v.queue.shift(),v.queueFiles?.shift());return true}
  if(k==='Enter'||k==='Ctrl+Enter'){
   if(stopped(s)||!s.provider)return true;
   if(v.pending){v.pending=false;s.notice='Turn resumed · Draft preserved';return true}
   const text=v.draft,files=v.files||[];
   if(!text.trim()&&!files.length)return true;
   if(files.length&&reviewFiles(s,k))return true;
   const memoryRequest=/^remember(?: that)?[,: ]+(.+)/is.exec(text.trim());
   if(memoryRequest){kbOpen(s,'remember',memoryRequest[1]);s.kb.direct=true;setDraft(v,'');return true}
   // Record queue and steer submissions now, never again on dequeue.
   remember(s,v,text);
   if(v.status==='Running'||v.cxPending){
    if(k==='Enter'||v.cxPending){v.queue.push(text||'Review the attached files.');(v.queueFiles??=[]).push(files)}
    else {
     v.steer=text||fileLabels(files);
     (v.steering??=[]).push({text:v.steer,files});
     if(v.job){v.job.steers.push(v.steer);(v.job.steerFiles??=[]).push(files)}
     v.pct=(v.pct||0)+Math.ceil(attachmentTokens(files)/1000);
     s.notice='Steered · '+v.steer.slice(0,32)+(files.length?' · '+files.length+' attached':'')
    }
   }else if(startJob(s,v,text,files)===false)return true;
   v.files=[];setDraft(v,'');delete v.undo;return true
  }
  return false
 }
 if(identity==='rig-review'){
  s.list=[{id:5,title:'Review CSV quoting',root:defaultRoot,ref:'main',status:'Saved',
   age:'8m',cost:'0.03',pct:3,draft:'',cursor:0,queue:[],
   turns:[['Review the CSV quoting tests.','The tests cover commas and escaped quotes.']]}];
  s.active=5
 }else s.list.unshift(s.list.splice(1,1)[0]);
 // The demo fixtures are newest first. Seed each checkout once, then record
 // submissions in their actual order, regardless of later F2 reordering.
 for(const v of [...s.list].reverse())for(const [text] of v.turns)remember(s,v,text);
 s.seeding=false;
 workState(s);launchHome();repository(s);obLoad(s);

 function advance(){
  rtTick(s);obTick(s);pfTick(s);exTick(s);
  if(s.onboard?.hint&&!--s.onboard.ttl)delete s.onboard.hint;
  while(s.inputUndos.length&&s.inputUndos[0].until<=Date.now())s.inputUndos.shift();
  if(s.notice!==s.lastNotice){s.lastNotice=s.notice;if(s.notice)s.apLast=s.notice;s.noticeLeft=apGet(s,"notices")==="Persistent"?-1:28}
  else if(s.notice&&s.noticeLeft>0&&!--s.noticeLeft)s.notice='';
  if(s.policyHold)return;
  const seed=s.list.find(v=>v.id===1);
  if(seed?.playSample&&!seed.ext?.pending&&!cagePaused(seed)&&!seed.job&&!seed.pending&&seed.status==='Running'&&!s.requests[1]?.waiting){
   const active=s.active;s.active=seed.id;
   if(!s.halts[0]&&!s.stage)s.streaming=true;
   if(s.stage===1||s.halts[0]){seed.reviewTime=(seed.reviewTime||0)+1;
    if(seed.reviewTime>35){s.stage=2;reportProgress(s);seed.playSample=false;if(seed.queue.length)seed.delay=8}}
   s.active=active
  }
  const front=s.front=s.active;
  for(const v of s.list.slice()){
   if(v.ext){s.active=v.id;extTick(s,v)}
   if(!v.job&&!v.delay)continue;
   s.active=v.id;tickRun(s,v);if(v.ex?.record)lcSave(s,v)
  }
  s.active=front;
  if(s.limited>=0&&s.resetTicks>0&&--s.resetTicks===0)restored(s);
  if(current(s).transitionTicks>0&&!s.overlay&&s.mode==='chat')current(s).transitionTicks--;
  const alert=currentAlert(s);
  if(alert&&--alert.ticks<=0)s.alerts=s.alerts.filter(a=>a!==alert);
  if(s.compactTicks>0)s.compactTicks--;
  const owner=current(s),pending=owner.cxPending;
  if(pending&&!s.waiting&&!owner.job?.request&&!owner.ext?.pending&&!--pending.ticks){
   delete owner.cxPending;
   if(cxPref(owner,'cleanup'))cxCleanup(s);
   cxCompact(s,pending.trigger,pending.q);cxSave(s);
   if(owner.queue.length&&owner.status!=='Running')owner.delay=6
  }
  if(!s.min&&apStyle(s).animate)s.t++;
  if(seed&&!seed.ext?.pending&&!cagePaused(seed)&&!seed.job&&!seed.pending&&!s.requests[1]?.waiting&&!(s.active===1&&['approve','ask'].includes(s.overlay))){
  s.active=1;
  if(s.streaming&&++s.pace>=8){
   s.pace=0;
   if(s.halts[0]||s.stage)s.streaming=false;
   else if(s.passed<23)s.passed++;
   else{
    s.streaming=false;s.passed=24;s.stage=1;
    const id=s.active;s.active=1;reportProgress(s);s.active=id;
    if(s.targetStop===0)s.targetStop=null
   }
  }
  s.active=front
  }
 }
 function choose(i,match=false){
  const rows=results(s);s.index=Math.min(Math.max(i,0),Math.max(0,rows.length-1));
  const v=selected(s);if(!v||!v.turns.length){s.turn=0;return}
  const q=s.query.trim().toLowerCase(),hit=match&&q?v.turns.findIndex(x=>x.join(' ').toLowerCase().includes(q)):-1;
  s.turn=hit>=0?hit:v.turns.length-1
 }
 function resume(v){
  if(v?.id===1&&v.status==='Running'&&v.permission!==1)v.playSample=true;
  if(v?.job?.request)(s.requests[v.id]??={}).waiting=v.job.request;
  s.scroll=0;s.openRow=-1;s.focus=-1;
  s.compactTicks=0;
  s.notice='';if(v.id!==s.active){s.prev=s.active;s.active=v.id}
  s.mode='chat';s.confirm=false;s.query='';choose(s.list.indexOf(v))
 }
 function compactHere(auto=false){
  const u=current(s);
  captureSummary(u,options[choice(s)].name,auto?'Auto':s.confirmSource||'Manual');
  s.confirmSource='';
  s.notice='';s.compactTicks=auto?32:0;
 }
 function insertLiteral(){
  const cur=current(s),literal='/'+s.term;
  replaceRange(cur,0,0,literal);
  if(['approve','ask'].includes(s.returnPanel?.overlay))s.waiting=s.returnPanel.overlay;
  s.overlay='';s.returnPanel=null;s.slash=false;s.term='';s.more=0;s.focus=-1
 }
 function updateFilter(text){
  s.term=s.slash?text:text.slice(0,32);s.more=0;
  if(s.slash&&/^recall +$/i.test(s.term)&&!repository(s).saving)s.more=1;
  if(s.slash&&pathTerm(s.term))insertLiteral()
 }
 // Results use the existing scoped input list. Keep queries transient and
 // preserve the draft, cursor, attachments and queue until an explicit edit.
 function findInputs(term){
  const query=cleanText(term).slice(0,160);
  const words=[...new Set(query.toLowerCase().match(/\S+/g)||[])];
  const items=repository(s).inputs.filter(e=>{
   const text=e.text.toLowerCase();
   return words.every(word=>text.includes(word))
  }).reverse();
  s.inputSearch={query,words,items,index:0}
 }
 function removeMatch(find,undo){
  const repo=repository(s),prior=pendingRemoval(s,repo);
  const item=undo?prior?.item:find.items[find.index];
  if(!item)return;
  const pos=undo?prior.pos:repo.inputs.indexOf(item);
  if(pos<0||!editHistory(s,repo,undo?'undo':'delete',item)){
   find.error=undo?'Could not restore input. Check local storage.':'Could not remove input. Check local storage.';return
  }
  if(undo){
   repo.inputs.splice(pos,0,item);s.inputUndos.pop()
  }else{
   repo.inputs.splice(pos,1);
   if(prior?.repo!==repo)s.inputUndos=[];
   s.inputUndos.push({repo,item,pos,until:Date.now()+8000})
  }
  findInputs(find.query);
  const updated=s.inputSearch,restored=updated.items.indexOf(item);
  updated.index=restored>=0?restored:Math.max(0,Math.min(find.index,updated.items.length-1));
  if(undo)updated.restored=true
 }
 function searchKey(k){
  if(s.overlay==='clearHistory'){
   if(k==='Escape'||k==='n'||k==='N'){s.overlay='';return true}
   if(k==='y'||k==='Y'||k==='confirmClear'){
    const repo=repository(s);
    if(!editHistory(s,repo,'clear')){s.clearError=true;return true}
    repo.inputs=[];s.inputUndos=s.inputUndos.filter(u=>u.repo!==repo);
    s.overlay='';s.inputSearch=null;s.recall=null;s.notice='Input history cleared';s.noticeLeft=28;
    return true
   }
   return !/^F(?:[1-9]|10)$/.test(k)&&!['reset','restart','prefix','style'].includes(k)
  }
  const find=s.overlay==='inputSearch'?s.inputSearch:null;
  if(!find){
   if(k!=='search')return false;
   if(s.gate==='open'&&s.provider&&!s.overlay&&s.mode==='chat'&&!s.confirm&&!s.prefix){
    const query=s.recall?.query??s.recall?.prefix??'';
    s.recall=null;s.overlay='inputSearch';findInputs(query)
   }
   return true
  }
  if(s.prefix||k==='prefix'||/^F(?:[1-9]|10)$/.test(k))return false;
  if(k==='Escape'){s.overlay='';s.inputSearch=null;return true}
  if(k==='Delete'||k==='undoInput'){removeMatch(find,k==='undoInput');return true}
  if(k==='Backspace'||k.startsWith('findInput:')||k.length===1){
   findInputs(k==='Backspace'?find.query.slice(0,-1):k.startsWith('findInput:')?k.slice(10):find.query+k);
   return true
  }
  const {items,index,query}=find;
  const step={ArrowDown:1,search:1,ArrowUp:-1,Home:-items.length,End:items.length,PageDown:5,PageUp:-5}[k];
  if(typeof step==='number'){
   find.index=Math.max(0,Math.min(items.length-1,index+step));return true
  }
  if(k.startsWith('match:')){find.index=Number(k.slice(6));k='Enter'}
  if(k==='Enter'||k==='ArrowRight'){
   if(!items[find.index])return true;
   s.overlay='';s.inputSearch=null;s.openRow=-1;s.scroll=0;s.focus=-1;
   // Use normal recall for the second Enter and for command validation.
   s.recall={prefix:'',query,words:find.words,items:items.slice().reverse(),index:items.length-1-find.index};
   if(k==='ArrowRight')historyKey('ArrowRight');
   return true
  }
  return ['Ctrl+Enter','Tab','ArrowLeft','runHeld','editQueue'].includes(k)
 }
 function historyKey(k){
  const v=current(s),browse=s.recall;
  if(!browse){
   if(k!=='ArrowUp'||s.gate!=='open'||!s.provider||s.mode!=='chat'||s.overlay||s.confirm||
      s.prefix||s.openRow>=0||s.scroll||s.focus>=0)return false;
   // Capture the original prefix once. Moving through matches never edits the draft.
   const prefix=v.draft.slice(0,v.cursor).toLowerCase(),all=repository(s,v).inputs;
   if(!prefix&&!all.length)return false;
   const items=prefix?all.filter(item=>item.text.toLowerCase().startsWith(prefix)):all;
   s.recall={prefix,items,index:items.length-1};return true
  }
  const entry=recalled(s);
  if(k==='ArrowUp'){if(browse.index>0)browse.index--;return true}
  if(k==='ArrowDown'){if(++browse.index>=browse.items.length)s.recall=null;return true}
  s.recall=null;
  if(k==='Escape')return true;
  if(!entry)return false;
  const submit=k==='Enter'||k==='Ctrl+Enter',write=k.startsWith('write:');
  if(!submit&&!write&&k.length!==1&&!['ArrowLeft','ArrowRight','Backspace','Home','End'].includes(k))return false;
  if(entry.command){
   // Reuse the regular dispatcher, including its current permission and model checks.
   key('slashDemo');
   if(!inlineMenu(s))return true;
   const text=write?k.slice(6):entry.text;
   key('filter:'+(text.startsWith('/')?text.slice(1):text));
   if(submit)key('Enter');
   else if(!write&&(k.length===1||k==='Backspace'))key(k);
   return true
  }
  if(submit){
   if(stopped(s)||v.pending)return true;
   const {draft,cursor,files,folds,undos,redos,goal}=v;
   setDraft(v,entry.text);v.files=[];
   key(k);
   Object.assign(v,{draft,cursor,files,folds,undos,redos,goal});return true
  }
  setDraft(v,entry.text);
  return k==='ArrowRight'
 }
 function key(k){
  if(s.gate==='open'&&s.provider&&!s.restricted&&!s.confirm&&!s.editor){
   if(k==='reviewStop'){lcOpen(s,'stop');return}
   if(k==='lcRecover'||s.overlay==='usage'&&!s.sub&&k==='m'){lcOpen(s,k==='lcRecover'?'recover':'calls');return}
   if(current(s).ex?.sim&&k==='finishDemo'){exStep(s,current(s));return}

   if(k.startsWith('exCase:')){const n=Number(k.slice(7));if(!exNames[n])return;go(newRecord(s));const v=current(s);initConversation(s,v);exLaunch(s,v,n);return}
   if(s.prefix&&k.toLowerCase()==='j'){s.prefix=false;exOpen(s,'cases');return}
   if(!s.overlay&&current(s).ex?.request&&k==='Tab'){exOpen(s,'interventions');return}
   if(current(s).ex?.sim&&!s.overlay&&!s.prefix&&s.mode==='chat'&&['Enter','Ctrl+Enter'].includes(k)&&current(s).draft){const draft=current(s).draft;go(newRecord(s));setDraft(current(s),draft);key(k);return}
   if((s.overlay==='execution'||exRelated(s))&&!s.prefix&&!/^F(?:[1-9]|10)$/.test(k)&&!['prefix','restart','reset','firstRun','configured','manualSetup','newSession','style'].includes(k)&&!k.includes('Demo')&&!k.includes('Case:')){exKey(s,k,key);return}
  }
  if(s.prefix&&k.toLowerCase()==='v'&&s.provider&&!s.confirm&&!s.editor&&!s.restricted){s.prefix=false;pfOpen(s);pfKey(s,'pfCases');return}
  if(k.startsWith('pfCase:')&&s.gate==='open'&&s.provider&&!s.restricted){
   go(newRecord(s));const v=current(s);initConversation(s,v);v.cxDemo=true;v.title='CSV export regression';v.turns=[['Fix CSV quoting','Inspect the recorded outcome in F9.']];v.status='Saved';v.pfIdentity=s.identity;v.proofs={1:pfFixture(v,k.slice(7))};pfOpen(s);return
  }
  if(s.overlay==='proof'&&!s.prefix&&!/^F(?:[1-9]|10)$/.test(k)&&!['prefix','reset','restart','firstRun','configured','manualSetup','slashDemo','newSession'].includes(k)&&!k.includes('Demo')&&!k.startsWith('obCase:')&&k!=='style'){pfKey(s,k);if(s.pfLaunch){const cmd=s.pfLaunch;delete s.pfLaunch;key(cmd)}return}
  if(k.startsWith('obCase:')){launchHome(true);s.detected=k==='obCase:existing';obScenario(s,k.slice(7));return}
  if(s.gate==='open'&&!['restart','reset','firstRun','manualSetup','configured'].includes(k)){
   if(s.overlay==='setup'){obKey(s,k);return}
   if(!s.overlay&&!s.provider&&(k==='login'||k==='F7')){obOpen(s,'login');return}
   if(!s.overlay&&!s.provider&&k.startsWith('write:/')){obPanel(s,'commands',{q:k.slice(7).toLowerCase()});return}
   if(!s.overlay&&!s.provider&&k==='prefix'){s.prefix=true;return}
   if(!s.overlay&&!s.provider&&s.prefix){s.prefix=false;if(k==='8')obPanel(s,'commands',{q:''});else if(k==='1')obOpen(s,'welcome');else obOpen(s,'login');return}
   if(!s.overlay&&!s.provider&&s.focus>=0&&k==='Backspace'){workshop(k);return}
   if(!s.overlay&&!s.provider&&s.focus>=0&&/^[a-z ]$/i.test(k)){workshop(k);return}
   if(!s.overlay&&s.onboard?.managed&&['F7','settings','config'].includes(k)){obOpen(s,'accounts');return}
   if(!s.overlay&&s.restricted&&['F4','F5','Ctrl+O','@','write:@','filesDemo','attachments','config','settings','editor','questionDemo','networkDemo'].includes(k)){obOpen(s,'trust');return}
   if(!s.provider&&s.overlay==='routing'){rtKey(s,k);return}
   if(k==='gettingStarted'){obOpen(s,'welcome');return}
   if(s.overlay==='help'&&['g','G'].includes(k)){obOpen(s,'welcome');return}
   if(!s.overlay&&!s.provider&&['/','write:/','slashDemo','F8','commandsDemo'].includes(k)){obPanel(s,'commands',{q:''});return}
   if(!s.provider&&k==='F1'){obOpen(s,'welcome');return}
   if(!s.provider&&!s.overlay&&(/^F[2-6]$/.test(k)||k==='@'||k==='filesDemo'||k==='write:@')){obOpen(s,'login');return}
   if(!s.provider&&k==='Escape'&&!home(s)){s.notice='Use /login to reconnect';return}
   if(!s.provider&&k==='Enter'&&!home(s)){obOpen(s,'login');return}
   if(!s.overlay&&s.restricted&&['@','filesDemo','write:@','prefix','Ctrl+O','approvalDemo','streamDemo','example'].includes(k)){obOpen(s,'trust');return}
   if(!s.overlay&&(s.restricted||s.onboard?.chatOnly)&&['Enter','Ctrl+Enter'].includes(k)&&current(s).draft&&s.focus<0){
    const v=current(s);v.turns.push([v.draft,s.restricted?'Restricted mode keeps project tools off. Use /trust to review.':'Chat only · Choose a tool-capable model in F7 for coding.']);v.status='Saved';setDraft(v,'');return
   }
  }
  if(s.gate==='open'&&s.provider&&!s.confirm&&!s.editor){
   if(k==='cancelCompact'&&!s.overlay&&current(s).cxPending){const u=current(s);delete u.cxPending;if(u.queue.length&&u.status!=='Running')u.delay=6;s.notice='Compaction cancelled';return}
   if(k==='cxLong'||k==='cxAuto'||k==='cxFailure'){
    go(newRecord(s));const u=current(s);initConversation(s,u);u.cxDemo=true;u.title='CSV export regression';u.status='Saved';u.turns=[['Fix quoting in exported reports.','Updated the CSV writer.'],['Keep the public API unchanged.','Regression tests passed on Linux.']];u.pct=164;cxState(u);
    if(k==='cxAuto'){quickPref(s,'sessions.isolation','Automatic');startJob(s,u,'Investigate the startup crash')}
    else if(k==='cxFailure'){u.cx.fail=true;cxCompact(s,'Manual')}
    else cxPanel(s,'context');return
   }
   if(k.startsWith('rtDemo:')){go(newRecord(s));initConversation(s,current(s));current(s).cxDemo=true;rtDemo(s,k.slice(7));return}
   if(s.overlay==='routing'&&!s.prefix&&!/^F(?:[1-9]|10)$/.test(k)&&!['prefix','reset','restart','slashDemo','continueDemo','newSession'].includes(k)){rtKey(s,k);return}
   if(s.overlay==='model'&&s.page==='list'&&!s.filter&&['!','+','=','*','search:!','search:+','search:=','search:*'].includes(k)){rtPanel(s,({'!':'routing','+':'providers','=':'local','*':'once'})[k.at(-1)],{from:'model'});return}
   if(s.overlay==='usage'&&!s.sub&&['r','R'].includes(k)){rtPanel(s,'usage',{from:'usage'});return}
   if(s.overlay==='workers'&&['a','A'].includes(k)){rtPanel(s,'consults',{from:'workers'});return}
   if(k==='rtConsults'){rtPanel(s,'consults');return}
   if(s.overlay==='context'&&!s.prefix&&!/^F(?:[1-9]|10)$/.test(k)&&!['prefix','restart','reset','slashDemo','continueDemo'].includes(k)){cxKey(s,k);return}
   if(s.mode==='history'&&!s.overlay&&['Ctrl+T','Tab'].includes(k)){cxOpen(s,'tasks');return}
   if(!s.overlay&&k==='tasksPanel'){cxOpen(s,'tasks');return}
   if(!s.overlay&&s.mode==='chat'&&k==='Escape'&&current(s).cx&&!s.waiting){
    const v=current(s),t=cxTask(v);
    if(t.prior&&!t.turns.length&&!cxLive(v)&&v.cx.tasks.some(a=>a.id===t.prior)){cxResume(s,v.cx.tasks.find(a=>a.id===t.prior));v.cx.tasks=v.cx.tasks.filter(a=>a!==t);s.notice='Previous task restored';return}
   }
   if(!s.overlay&&s.mode==='chat'&&!s.waiting&&current(s).ext?.pending&&['Enter','Ctrl+Enter'].includes(k)){extOpen(s,'pending');return}
   if(k.startsWith('kbDemo:')){
    const a=k.slice(7),v=current(s);
    if(a==='update'){v.kbUpdate='review-exports';if(v.kbTrust)delete v.kbTrust['review-exports'];kbOpen(s,'skill','review-exports')}
    else if(a==='reload'){kbOpen(s,'instructions');const root=kbPlan(s).instructions[1];kbEdit(s,root);s.kb.text=root.text+'\nPreserve public interfaces.';setDraft(s.kb.doc,s.kb.text);s.kb.page='diff'}
    else if(a==='suggest'){kbOpen(s,'remember','Use the Linux runner for CSV regression tests.');s.kb.a.origin='Suggested · Parent review'}
    else kbOpen(s,a);return
   }
   if(s.overlay==='knowledge'&&!['prefix','reset','restart','firstRun','manualSetup','configured','slashDemo'].includes(k)&&!/^F(?:[1-9]|10)$/.test(k)&&!s.prefix){kbKey(s,k);return}
   if(!s.overlay&&s.mode==='chat'&&k==='Tab'&&!s.waiting&&!current(s).ext?.pending&&current(s).kbSuggestion){
    const item=current(s).kbSuggestion;delete current(s).kbSuggestion;kbOpen(s,'remember',item.text);s.kb.a=item;return
   }
   if(k.startsWith('extDemo:')){extOpen(s,k.slice(8));return}
   if(k==='mcp'||k==='plugins'){extOpen(s,k);return}
   if(k==='Tab'&&!s.overlay&&!s.waiting&&s.mode==='chat'&&current(s).ext?.pending){extOpen(s,'pending');return}
   if(s.overlay==='extensions'&&!['prefix','reset','restart','firstRun','manualSetup','configured','slashDemo'].includes(k)&&!/^F(?:[1-9]|10)$/.test(k)&&!s.prefix){
    extKey(s,k);return
   }
   if(s.prefix&&/^[mM]$/.test(k)){s.prefix=false;extOpen(s,'mcp');return}
  }
  if(s.overlay==='settings'&&!['reset','restart','firstRun','manualSetup','configured'].includes(k)&&!/^F(?:[1-9]|10)$/.test(k)){
   if(k==='prefix'){s.prefix=true;return}
   if(!s.prefix){settingsKey(s,k);return}
  }
  if(s.prefix&&/^[hH]$/.test(k)){s.prefix=false;if(!s.overlay&&current(s).held)key('runHeld');return}
  if(s.editor&&editAction(s,k))return;
  if(s.prefix&&/^[nzbx]$/i.test(k)){
   s.prefix=false;key(({n:'networkDemo',b:'cacheDemo',z:'cycleCage',x:'whyBlocked'})[k.toLowerCase()]);return
  }
  if(s.prefix&&/^[fic]$/i.test(k)){
   s.prefix=false;key(({f:'attachments',i:'toggleIndex',c:'changeFile'})[k.toLowerCase()]);return
  }
  if(s.prefix&&/^[ekptwdyu]$/i.test(k)){
   s.prefix=false;key(({e:'editQueue',k:'killRight',p:'editPaste',t:'viewPrompt',w:'approvalDemo',d:'failDemo',y:'questionDemo',u:'shortDemo'})[k.toLowerCase()]);return
  }
  if(inlineMenu(s)&&k.startsWith('paste:')){
   const literal='/'+s.term+k.slice(6);key('Escape');key('paste:'+literal);return
  }
  if(searchKey(k))return;
  if(!s.recall&&editAction(s,k))return;
  if(s.recall){
   if(historyKey(k))return;
   if(editAction(s,k))return
  }else if(historyKey(k))return;
  if(k==='slashDemo'){
   if(s.gate!=='open'||!s.provider||s.confirm||s.targetStop!==null)return;
   if(inlineMenu(s))return;
   if(s.overlay!=='more')key('F8');
   s.term='';s.more=0;s.slash=true;return
  }
  if(workshop(k))return;
  if(['workersDemo','outputDemo','commandsDemo','pluginDemo'].includes(k)){
   if(s.targetStop!==null||s.confirm)return;
   if(k==='outputDemo'||k==='workersDemo'){
    if(s.overlay==='more')key('Escape');
    key('show');key(k==='outputDemo'?'F5':'F4');return
   }
   if(s.overlay!=='more')key('F8');
   s.term=k==='pluginDemo'?'plugin':'';s.more=0;s.slash=false;
   return
  }
  if(k==='prefix'){s.prefix=!s.prefix;s.demo=false;return}
  if(s.prefix){s.prefix=false;if(/^[0-9]$/.test(k))k='F'+(k==='0'?10:k);else if(!/^F(?:[1-9]|10)$/.test(k))return}
  if(s.overlay==='more'&&s.slash&&k==='F8'){
   s.slash=false;s.term='';s.more=0;return
  }
  if(s.overlay==='more'&&(k==='Escape'||k==='F8')){
   Object.assign(s,s.returnPanel||{overlay:'',mode:'chat'});
   s.returnPanel=null;s.term='';s.more=0;s.slash=false;return
  }
  if(k==='F8'&&!s.confirm&&s.targetStop===null){
   s.returnPanel={overlay:s.overlay,mode:s.mode,logFind:s.logFind,fromCompaction:s.fromCompaction};
   s.overlay='more';s.mode='chat';s.logFind=null;s.fromCompaction=null;
   s.term='';s.more=0;s.slash=false;s.find=false;return
  }
  if(k==='fallbackDemo'&&s.targetStop===null){openFallback(s);return}
  if(k==='shortDemo'||k==='weeklyDemo'){simulateWindow(s,k==='weeklyDemo'?1:0);return}
  if(s.fromCompaction&&originalKey(s,k))return;
  if(k==='F3'&&s.overlay==='usage'&&['events','summary'].includes(s.sub)&&summaryAt(s)?.source){openOriginal(s);return}
  if(s.overlay==='output'&&s.output==='B'&&commandRows(s).length){
   if(logKey(s,k))return
  }else s.logFind=null;
  if(s.targetStop!==null){
   const w=workers(s)[s.targetStop];
   if(k==='Escape'){s.targetStop=null;return}
   if(k==='Enter'){
    s.targetStop=null;
    if(w&&w.status==='Running'){if(!w.i)s.streaming=false;s.halts[w.i]=w.elapsed;s.detail=0;reportProgress(s)}
    return
   }
   if(!['reset','style','nextEvent','n','N'].includes(k))return
  }
  if(k==='layoutA'||k==='layoutB'||k==='failureDemo'||k==='streamDemo'){
   if(!lab(s)){const sample=s.list.find(t=>t.id===1);if(!sample)return;resume(sample)}
   if(k==='streamDemo'){
    if(s.stage||s.halts[0])return;
    s.streaming=!s.streaming;s.pace=0;
    if(s.streaming&&s.overlay!=='output')setOutput(s,'A')
   }else if(k==='failureDemo'){setOutput(s,s.overlay==='output'?s.output:'A');s.agent=3;s.tops[3]=null;s.offsets[3]=0}
   else setOutput(s,k.slice(-1));
   return
  }
  if(k==='F5'&&s.overlay!=='output'){if(s.agent>=commandRows(s).length||current(s).ext?.calls.length)s.agent=0;s.output=s.defaultOutput;s.backOutput=''}
  if(s.overlay==='output'){
   const rows=commandRows(s),row=rows[s.agent];
   if(row&&s.output==='B'){
    if(k==='w'||k==='W'){quickPref(s,'output.wrap',!s.wrap);return}
    if(!s.wrap&&['PanLeft','PanRight','[',']'].includes(k)){
     const {limit,offset}=displayRows(s,row.lines);
     s.offsets[s.agent]=Math.min(limit,Math.max(0,offset+(k==='['||k==='PanLeft'?-16:16)));return
    }
   }
   if(k==='Escape'&&s.backOutput){s.output=s.backOutput;s.backOutput='';return}
   if(k==='a'||k==='b'||k==='A'||k==='B'){setOutput(s,k.toUpperCase());return}
   if((k==='p'||k==='P')&&row){key('streamDemo');return}
   if(k==='Enter'&&row){
    s.output=s.output==='A'?'B':'A';s.backOutput=s.output===s.defaultOutput?'':s.defaultOutput;return
   }
   if(k.startsWith('pickCmd:')&&row){s.agent=Number(k.slice(8));return}
   if(row&&['ArrowRight','ArrowLeft','ArrowUp','ArrowDown','End','Home','PageDown','PageUp'].includes(k)){
    if(['ArrowRight','ArrowLeft'].includes(k)||s.output==='A'&&['ArrowUp','ArrowDown'].includes(k)){
     const step=['ArrowRight','ArrowDown'].includes(k)?1:-1;
     s.agent=(s.agent+rows.length+step)%rows.length
    }else{
     const {rows:parts,height,top,max}=displayRows(s,row.lines);
     const next=k==='Home'?0:k==='End'?max:top+({ArrowDown:1,ArrowUp:-1,PageDown:height,PageUp:-height}[k]||0);
     const part=parts[Math.max(0,next)];
     s.tops[s.agent]=next>=max?null:{idx:part.idx,col:part.col}
    }
    return
   }
  }
  if(!current(s).job&&(k==='newTurn'||(s.overlay==='workers'&&['t','T'].includes(k)))){
   if(s.active===1&&current(s).turns.length===3){
    beginTurn(s,current(s));
    current(s).turns.push(['Give me the latest status.','']);s.demoTurn=true;
    reportProgress(s)
   }
   return
  }
  if(k==='openList'||k==='emptyDemo'){
   resume(s.list.find(v=>v.id===(k==='emptyDemo'?3:1)));s.overlay='workers';s.detail=0;s.older=false;s.worker=0;syncList(s);return
  }
  if(k==='nextEvent'||(s.overlay==='workers'&&(k==='n'||k==='N'))){
   if(cagePaused(current(s)))return;
   const next=workers(s).find(w=>w.status==='Running');
   if(next&&!current(s).pending){
    s.stage=next.i+1;s.streaming=false;reportProgress(s);
    if(s.targetStop===next.i)s.targetStop=null
   }
   return
  }
  if(k==='F4'&&s.overlay!=='workers'){s.detail=0;s.older=false;s.worker=0;syncList(s)}
  if(s.overlay==='workers'){
   if(s.detail===1&&(k==='b'||k==='B')){cxPanel(s,'worker');return}
   if(s.detail===1&&(k==='g'||k==='G')){const w=workers(s)[s.worker];if(w)kbOpen(s,'usage','',w.role);return}
   if(s.detail===1&&(k==='m'||k==='M')){const w=workers(s)[s.worker];if(w)extOpen(s,'mcp',w.role);return}
   if(k==='s'||k==='S'){
    const w=workers(s)[s.worker];
    if(s.detail===1&&w?.status==='Running')s.targetStop=w.i;
    return
   }
   if(k==='Escape'&&s.detail){s.detail--;return}
   const {ids,past}=sections(s);
   if(!s.detail&&k==='Escape'&&s.older){s.older=false;s.worker=-1;return}
   if(!s.detail&&past.length&&(k==='historyRow'||k==='h'||k==='H'||k==='Enter'&&s.worker===-1)){
    s.older=!s.older;s.worker=s.older?past[0].i:-1;return
   }
   if(k.startsWith('worker:')){const id=Number(k.slice(7));if(ids.includes(id))s.worker=id;return}
   if(k==='Enter'&&ids.length&&s.worker>=0){if(s.detail<2)s.detail++;return}
   if(['ArrowDown','ArrowRight','ArrowLeft','ArrowUp'].includes(k)){
    const list=s.detail?ids.filter(i=>i!==-1):ids;
    if(list.length){const delta=k==='ArrowDown'||k==='ArrowRight'?1:-1;s.worker=list[(list.indexOf(s.worker)+delta+list.length)%list.length]}
    return
   }
  }
  if(k==='style'){s.min=!s.min;return}
  if(k==='taskDemo'||k==='task'){
   const u=current(s);s.overlay='';s.mode='chat';s.confirm=false;s.notice='';
   if(u.taskAt===u.turns.length)return;
   u.undo={pct:u.pct,taskAt:u.taskAt,compacted:u.compacted,before:u.before,fresh:u.fresh,taskNo:u.taskNo};
   Object.assign(u.undo,{kbQuery:u.kbQuery,kbPin:u.kbPin,kbStop:u.kbStop,kbWarning:u.kbWarning,kbSuggestion:u.kbSuggestion});
   u.kbQuery='';u.kbPin=[];u.kbStop=[];delete u.kbSuggestion;delete u.kbWarning;
   u.taskAt=u.turns.length;u.taskNo=(u.taskNo||1)+1;u.fresh=u.isolate!==false;
   if(u.fresh){u.undo.context=u.ext&&{loaded:u.ext.loaded,results:u.ext.results,catalogue:u.ext.catalogue};extReset(u);u.pct=0;u.compacted=false}
   return
  }
  if(k==='isolation'){cxOpen(s,k);return
  }
  if(k==='undoBoundary'&&s.mode==='chat'&&!s.overlay&&!s.confirm){
   const v=current(s),t=v.cx&&cxTask(v);
   if(t?.prior&&!t.turns.length&&v.taskAt===v.turns.length&&!cxLive(v)&&!v.pending&&!s.waiting&&!v.job?.request){
    const prev=v.cx.tasks.find(a=>a.id===t.prior);if(prev){cxResume(s,prev);t.archived=true;return}
   }
  }
  if(k==='undoBoundary'&&s.mode==='chat'&&!s.overlay&&!s.confirm&&current(s).undo&&current(s).taskAt===current(s).turns.length){
   const u=current(s);if(u.undo.context&&u.ext)Object.assign(u.ext,u.undo.context);delete u.undo.context;Object.assign(u,u.undo);
   delete u.undo;s.notice='Previous task restored';return
  }
  if(k==='limitsDemo'||k==='missingDemo'||k==='moreWindows'){
   if(k==='moreWindows')s.extraWindows=!s.extraWindows;
   s.limitTop=0;
   if(k==='missingDemo')s.missing=!s.missing;
   s.mode='chat';s.overlay='usage';s.tab=2;s.sub='';s.confirm=false;return
  }
  if(k==='pressureDemo'&&policyFor(current(s))===0){
   current(s).pct=Math.round(options[choice(s)].cap*.91);
   compactHere(true);
   if(s.overlay==='usage'&&['summary','events'].includes(s.sub))s.event++;
   else if(s.overlay==='usage'){s.tab=0;s.sub=''}
   return
  }
  if(['switchDemo','usageDemo','contextDemo','pressureDemo'].includes(k)){
   s.mode='chat';s.overlay='';s.confirm=false;s.sub='';
   if(k==='switchDemo')key('F2');
   if(k==='contextDemo'||k==='usageDemo'){key('F6');s.tab=k==='contextDemo'?0:1}
   if(k==='pressureDemo'){
    const u=current(s);u.pct=Math.round(options[choice(s)].cap*.91);u.compacted=false;
    s.compactTicks=0;
    if(policyFor(u)===1){key('F6');s.confirmSource='Approved';s.sub='confirm'}
    else {key('F6');s.tab=0}
   }
   return
  }
  {
   const u=current(s);
   if(k==='F6'){cxState(u);s.sub='';s.tab=0;s.limitTop=0}
   if(k==='meter'){if(s.overlay!=='usage')key('F6');s.sub='';s.tab=0;return}
   if(s.overlay==='usage'&&!/^F(?:[1-9]|10)$/.test(k)&&!['show','reset','ask','approve','slashDemo','limit','long','effort'].includes(k)){
    const step=k==='ArrowDown'||k==='ArrowRight'?1:k==='ArrowUp'||k==='ArrowLeft'?-1:0;
    if(['backup','backupConfirm'].includes(s.sub)){backupKey(s,k);return}
    if(!s.sub&&s.tab===0&&['Enter','d','D'].includes(k)){cxPanel(s,'context',{f6:true});return}
    if(!s.sub&&s.tab===0&&['C','c'].includes(k)){cxPanel(s,'compact',{f6:true});return}
    if(!s.sub&&s.tab!==2&&['g','G'].includes(k)){kbOpen(s,'usage');return}
    if(!s.sub&&s.tab!==2&&['x','X'].includes(k)){extOpen(s,'usage');s.extPanel.fromUsage=true;return}
    if(!s.sub&&s.tab===2&&['b','B'].includes(k)){openFallback(s);return}
    if(['tools','result'].includes(s.sub)){toolKey(s,k);return}
    if(s.tab!==2&&!s.sub&&['t','T','tools'].includes(k)&&toolCalls(u,s.tab).length){
     s.sub='tools';s.toolIndex=0;s.toolType=0;s.toolTop=0;return
    }
    const events=compactions(u);
    if(s.sub==='summary'&&events.length){
     const max=Math.max(0,narrowSummary(summaryAt(s)).length-7);
     if(k==='Escape'){s.sub='events';return}
     if(k==='ArrowLeft'||k==='ArrowRight'){
      s.event=Math.min(events.length-1,Math.max(0,s.event+(k==='ArrowLeft'?1:-1)));s.summaryTop=0
     }else{
      const delta={ArrowUp:-1,ArrowDown:1,PageUp:-7,PageDown:7,Home:-Infinity,End:Infinity}[k]||0;
      s.summaryTop=Math.max(0,Math.min(max,s.summaryTop+delta))
     }
     return
    }
    if(s.sub==='events'&&events.length){
     if(k==='Escape'){s.sub='';return}
     if(k.startsWith('event:')){
      const i=Number(k.slice(6));
      if(events[i])s.event=i;
      return
     }
     if(k==='Enter'){s.sub='summary';s.summaryTop=0;return}
     const delta={ArrowUp:-1,ArrowDown:1,PageUp:-5,PageDown:5,Home:-Infinity,End:Infinity}[k]||0;
     s.event=Math.max(0,Math.min(events.length-1,s.event+delta));
     return
    }
    if(!s.sub&&s.tab===0&&events.length&&['Enter','h','H','historyCompactions'].includes(k)){
     s.sub='events';s.event=0;return
    }
    if(k==='Escape'){if(s.sub)s.sub='';else s.overlay='';return}
    if(s.sub==='policy'){
     if(step)s.option=(s.option+3+step)%3;
     if(k.startsWith('pickPolicy:'))s.option=+k.split(':')[1];
     if(k==='Enter'){quickPref(s,'context.autocompact',prefByKey.get('context.autocompact').values[s.option]);s.sub='';s.tab=0}
     return
    }
    if(s.sub==='confirm'){
     if(k==='Enter'){compactHere();s.sub='';s.tab=0}
     return
    }
    if(s.tab===2&&['ArrowUp','ArrowDown','PageUp','PageDown','Home','End'].includes(k)){
     const {top,max}=allowances(s);
     const delta={ArrowUp:-1,ArrowDown:1,PageUp:-7,PageDown:7,Home:-Infinity,End:Infinity}[k];
     s.limitTop=Math.min(max,Math.max(0,top+delta));return
    }
    if(k==='w'||k==='W'){key('moreWindows');return}
    const order=[1,0,2];
    if(step)s.tab=order[(order.indexOf(s.tab)+3+step)%3];
    if(k==='limitsTab'||k==='3'){s.tab=2;s.limitTop=0}
    if(k==='1')s.tab=1;
    if(k==='2')s.tab=0;
    if(k==='Enter'&&s.tab===2){key('F7');return}
    if(k==='m'||k==='M'){key('missingDemo');return}
    if(k==='p'||k==='P'){key('pressureDemo');return}
    if(k==='usageTab')s.tab=1;
    if(k==='contextTab')s.tab=0;
    if(k==='a'||k==='A'){s.option=policyFor(u);s.sub='policy'}
    if((k==='c'||k==='C')&&!u.compacted&&u.pct>32){s.confirmSource='Manual';s.sub='confirm'}
    if(k==='Enter'&&s.tab===1)s.tab=0;
    else if(k==='Enter'&&s.tab===0){s.option=policyFor(u);s.sub='policy'}
    return
   }
  }
  if((k==='ask'||k==='approve')&&s.waiting==='blocked')return;
  if(k==='ask'||k==='approve'){
   s.waiting='';s.mode='chat';s.confirm=false;s.overlay=k;s.pick=-1;s.details=false;s.reply='';s.notice='';return
  }
  if(['approve','ask'].includes(s.overlay)&&(/^F(?:[1-9]|10)$/.test(k)||['Escape','Tab','slashDemo','show','limit','effort'].includes(k))){
   s.waiting=s.overlay;if(s.overlay==='approve')s.pick=-1;
  }
  if(k==='openBranch'&&s.mode==='history'&&!s.overlay&&selected(s)?.turns.length){s.confirm=true;return}
  if(['approve','ask'].includes(s.overlay)&&!/^F(?:[1-9]|10)$/.test(k)&&!['limit','reset','long','show','effort'].includes(k)){
   const ask=s.overlay==='ask';
   if(k==='Tab'||k==='Escape'){s.waiting=s.overlay;s.overlay='';return}
   if(!ask&&(k==='details'||k===' '||k==='d')){s.details=!s.details;if(!s.details&&s.pick===2)s.pick=-1;return}
   if(k.startsWith('answer:'))s.pick=Number(k.slice(7));
   if(['ArrowDown','ArrowRight','ArrowUp','ArrowLeft'].includes(k)){
    const dir=['ArrowDown','ArrowRight'].includes(k)?1:-1,n=ask||s.details?3:2;
    s.pick=s.pick<0?ask?(dir===1?0:n-1):(dir===1?1:0):(s.pick+n+dir)%n;return
   }
   if(ask){
    if(k.startsWith('reply:')){s.pick=2;s.reply=k.slice(6,66)}
    if(k==='Backspace'){s.pick=2;s.reply=s.reply.slice(0,-1)}
    if(k.length===1&&k>=' '&&k<='~'){
     if(s.pick!==2&&'123'.includes(k))s.pick=Number(k)-1;
     else{s.pick=2;s.reply=(s.reply+k).slice(0,60)}
    }
   }
   if(k==='Enter'&&s.pick>=0){
    if(!ask&&s.pick===2&&!s.details)return;
    const answer=ask?['Client','Host',s.reply.trim()][s.pick]:['Allowed once','Denied','Allowed for this session'][s.pick];
    if(!answer)return;
    s.notice=(ask?'Answer · ':'zcage · ')+answer.slice(0,38);
    replyToRequest(s,ask,s.notice);s.waiting='';s.overlay='';
   }
   return
  }
  if(k==='Tab'&&!s.overlay&&!s.confirm&&s.mode==='chat'&&s.waiting){s.overlay=s.waiting;s.waiting='';if(s.overlay==='approve')s.pick=-1;return}
  if(k==='effort'&&!s.confirm){editEffort(s,true);return}
  if(k==='write:/effort'||k==='search:/effort'){editEffort(s,true);return}
  if(k==='/'&&s.overlay==='model'&&s.page==='list'&&!s.filter){s.overlay='';key('F8');s.slash=true;return}
  if(k==='long'){
   const look=s.framed,min=s.min;
   Object.assign(s,agentSession(identity,store,memoryPrefs).state);s.framed=look;s.min=min;
   current(s).pct=142;s.mode='chat';begin(s);s.target=3;return
  }
  if(k==='limit'){
   if(s.limited>=0)restored(s);else hitLimit(s);
   return
  }
  if(k==='show'){s.returnPanel=null;s.fromCompaction=null;s.detail=0;s.overlay='';s.confirm=false;s.mode='chat';return}
  if(s.overlay==='model'&&!/^F(?:[1-9]|10)$/.test(k)){selectKey(s,k);return}
  if(!s.overlay&&s.mode==='chat'&&!s.confirm){
   if(k==='Enter'||k==='Ctrl+Enter'){
    if(stopped(s))return
    if(current(s).pending){current(s).pending=false;s.notice='Turn resumed · Draft preserved';return}
    s.notice=''
   }
   if(k.startsWith('write:')){const v=current(s);replaceRange(v,0,v.draft.length,k.slice(6));return}
  }
  if(!s.overlay&&!s.confirm&&s.mode==='chat'&&k==='Home'){s.list.find(x=>x.id===s.active).cursor=0;return}
  if(!s.overlay&&!s.confirm&&s.mode==='chat'&&k==='/'&&s.list.find(x=>x.id===s.active).cursor===0){key('F8');s.slash=true;return}
  if(/^F(?:[1-9]|10)$/.test(k)){
   const view=views[Number(k.slice(1))-1];
   if(!s.confirm&&['approve','ask'].includes(s.overlay)&&view!=='more')s.waiting=s.overlay;
   if(s.overlay==='more'){
    if(['ask','approve'].includes(s.returnPanel?.overlay))s.waiting=s.returnPanel.overlay;
    s.returnPanel=null;s.overlay='';s.mode='chat';s.query='';choose(s.list.findIndex(x=>x.id===s.active))
   }
   if(s.confirm){if(view==='help')s.overlay=s.overlay?'':'help';return}
   if(view==='quick'||view==='history'){
    if(s.mode===view&&!s.overlay){key('Escape');return}
    if(s.mode==='chat'){s.query='';choose(s.list.findIndex(x=>x.id===s.active))}s.overlay='';s.mode=view;return
   }
   if(view==='execution'){if(s.restricted)obOpen(s,'trust');else if(!s.provider)obOpen(s,'login');else if(s.overlay==='execution')s.overlay='';else exOpen(s);return}
   if(view==='proof'){if(s.restricted)obOpen(s,'trust');else if(!s.provider)obOpen(s,'login');else if(s.overlay==='proof')s.overlay='';else pfOpen(s);return}
   if(view==='model'&&s.overlay!=='model'){begin(s);return}
   s.overlay=s.overlay===view?'':view;s.more=0;return
  }
  if(k==='Escape'&&s.overlay){s.overlay='';return}
  if(s.overlay==='rename'){
   if(k==='Enter'&&s.title.trim()){s.list.find(x=>x.id===s.active).title=s.title.trim();s.overlay='';return}
   if(k==='Backspace'){s.title=s.title.slice(0,-1);return}
   if(k.startsWith('filter:')){s.title=k.slice(7,47);return}
   if(k.length===1&&k>=' '&&k<='~')s.title=(s.title+k).slice(0,40);
   return
  }
  if(s.overlay){
   const delta=k==='ArrowDown'||k==='ArrowRight'?1:k==='ArrowUp'||k==='ArrowLeft'?-1:0;
   if(s.overlay==='help'){
    if(/^[0-9]$/.test(k))key('F'+(k==='0'?10:k));return
   }
   if(s.overlay==='more'){
    const short=compact(s),args=slashArgs(s),list=args?args.items:commands(s);
    if(['Home','End','PageUp','PageDown'].includes(k)){
     const n=inlineMenu(s)?3:5;
     s.more=Math.max(0,Math.min(list.length-1,k==='Home'?0:k==='End'?list.length-1:s.more+(k==='PageUp'?-n:n)));
     return
    }
    if(k==='find'||short&&k==='/'){s.find=true;s.more=0;return}
    if(k.startsWith('filter:')){s.find=true;updateFilter(k.slice(7));return}
    if(s.slash&&k==='ArrowRight'){
     const next=commandCompletion(s,list[s.more],args);
     if(next!==null)updateFilter(next)
     return
    }
    if(delta){s.more=list.length?(s.more+list.length+delta)%list.length:0;return}
    if(k==='Backspace'){
     if(!s.term&&s.slash){key('Escape');return}
     if(!s.term&&s.find){s.find=false;s.more=0;return}
     updateFilter(s.term.slice(0,-1));return
    }
    if(k.startsWith('option:')){s.more=+k.slice(7);k='Enter'}
    if(short&&/^[1-4]$/.test(k)){s.more=+k-1;k='Enter'}
    if(k==='Enter'){
     const item=list[s.more];if(!item||item.disabled)return;
     const [,action,f]=args?[]:item;
     if(action==='recall'){
      s.term='recall ';s.slash=true;s.more=repository(s).saving?0:1;return
     }
     if(s.slash&&!Object.hasOwn(knowledgeNames,args?.alias||action)&&args?.alias!=='mcp'&&args?.alias!=='set'&&action!=='search'&&action!=='clearhistory'&&action!=='editor'&&args?.alias!=='recall')remember(s,current(s),args?'/'+args.alias+' '+item.name:'/'+slashName(action),true);
     if(['ask','approve'].includes(s.returnPanel?.overlay))s.waiting=s.returnPanel.overlay;
     s.returnPanel=null;s.overlay='';s.mode='chat';s.query='';s.sub='';s.term='';s.slash=false;
     choose(s.list.findIndex(x=>x.id===s.active));
     if(s.restricted&&!Object.hasOwn(apCommands,args?.alias||action)&&!Object.hasOwn(obCommands,args?.alias||action)&&!['usage','help','model','providers','local','exitApp'].includes(args?.alias||action)){obOpen(s,'trust');return}
     if(args)args.run(s,item,key);
     else if(Object.hasOwn(operatorActions,action))operatorRun(s,action,key);
     else if(Object.hasOwn(apCommands,action))apOpen(s,action);
     else if(Object.hasOwn(exCommands,action))exOpen(s,action);
     else if(Object.hasOwn(pfCommands,action))pfOpen(s,action);
     else if(Object.hasOwn(obCommands,action))obOpen(s,action);
     else if(Object.hasOwn(rtCommands,action))rtOpen(s,action,args?.value);
     else if(Object.hasOwn(cxNames,action))cxOpen(s,action);
     else if(action.startsWith('skill '))kbOpen(s,'skill',action.slice(6));
     else if(Object.hasOwn(knowledgeNames,action))kbOpen(s,action);
     else if(action==='clearhistory'){s.overlay='clearHistory';s.clearError=false}
     else if(action==='editor')key('editor')
     else if(action==='search')key('search')
     else if(action==='replay'){const run=cargoReplay.suggest(s)[0];if(run)cargoReplay.run(s,run);else s.notice=cargoReplay.empty}
     else if(action==='notes'||action==='docreview')extDraft(s,action)
     else if(action==='local.usage'){extOpen(s,'plugins');extPush(s,'build')}
     else if(f){if(s.mode!==views[+f[1]-1])key(f)}
     else if(action==='rename'){s.overlay='rename';s.title=''}
     else if(action==='branch'){
      if(current(s).turns.length)s.confirm=true;
      else s.notice='No turns in this session yet'
     }
     else if(action==='minimal'||action==='pulse'){quickPref(s,'appearance.style',action==='minimal'?'Minimal':'Pulse','user')}
     else key(action)
     return
    }
    if((k==='literal'||k==='Tab')&&s.slash){insertLiteral();return}
    if(!short&&k.length===1&&k>=' '&&k<='~')updateFilter(s.term+k);
    return
   }
   return
  }
  if(k==='branch'&&s.mode!=='history')return
  if(k==='Escape'){if(s.confirm)s.confirm=false;else if(s.mode!=='chat')resume(s.list.find(v=>v.id===s.active));return}
  if(s.confirm){
   if(k==='ArrowLeft'||k==='ArrowRight'){
    s.turn=Math.max(0,Math.min(selected(s).turns.length-1,s.turn+(k==='ArrowLeft'?-1:1)));return
   }
   if(k==='Enter'){
    const v=selected(s),id=Math.max(6,...s.list.map(x=>x.id))+1,turn=s.turn+1;
    const copy={...v,life:undefined,ex:undefined,proofs:undefined,routing:undefined,rtRun:undefined,cx:undefined,cxPending:undefined,taskAt:undefined,taskNo:undefined,kbQuery:undefined,kbLocal:undefined,kbPin:undefined,kbStop:undefined,kbSuggestion:undefined,kbEvents:undefined,kbTrust:undefined,ext:undefined,settings:undefined,steering:[],folds:[],undos:[],redos:[],killed:'',work:undefined,job:undefined,runs:undefined,delay:0,files:[],queueFiles:[],held:false,grant:undefined,audit:[],permission:0,steer:'',switches:(v.switches||[]).filter(e=>e.turn<=turn),temporary:undefined,backup:undefined,transitionTicks:0,pending:false,compactions:[],policy:undefined,compacted:false,before:undefined,title:v.title.split(' · fork')[0]+' · fork '+(id-6),id,status:'New',age:'now',draft:'',cursor:0,queue:[],parent:v.id,point:turn,cost:'0.00',pct:null,turns:v.turns.slice(0,turn).map(x=>x.slice())};
    s.list.unshift(copy);resume(copy)
   }
   return
  }
  if(['compare','quick','history'].includes(k)){s.mode=k;return}
  if(k==='previous'){resume(s.list.find(v=>v.id===s.prev));return}
  if(s.mode==='chat'){
   const v=s.list.find(x=>x.id===s.active);
   if([...k].length===1&&k>=' ')replaceRange(v,v.cursor,v.cursor,k)
   return
  }
  if(k==='clear'||k==='Backspace'||k.startsWith('query:')||k.length===1&&k>=' '&&k<='~'){
   s.query=(k==='clear'?'':k==='Backspace'?s.query.slice(0,-1):k.startsWith('query:')?k.slice(6):s.query+k).slice(0,40);
   choose(0,true);return
  }
  if(k==='ArrowUp'||k==='ArrowDown'){choose(s.index+(k==='ArrowUp'?-1:1),true);return}
  if(k.startsWith('row:')){choose(+k.slice(4),true);return}
  const v=selected(s);if(!v)return;
  if(k==='Enter'){resume(v);return}
  if(k==='branch'&&v.turns.length){s.confirm=true;return}
  if(k==='ArrowLeft'||k==='ArrowRight'||k.startsWith('turn:')){
   if(s.mode==='quick')s.mode='history';
   s.turn=Math.min(v.turns.length-1,Math.max(0,k.startsWith('turn:')?+k.slice(5):s.turn+(k==='ArrowLeft'?-1:1)))
  }
 }
 return {state:s,key,advance,grid:()=>cells(s)}
}
function cells(s){
 const fullscreen=s.overlay==='output'&&s.output==='B'&&commandRows(s).length>0;
 const W=fullscreen?s.screenCols||76:76,H=fullscreen?s.screenRows||24:24;
 const a=Array.from({length:H},()=>Array.from({length:W},()=>[' ',fg,0,0,'']));
 function put(x,y,v,c=fg,b=0,h=null,id=''){
  v=flatText(String(v));
  if(y<0||y>=H||x<0||x+[...v].length>W)throw Error('Out of grid '+[s.n,s.k,x,y,v]);
  for(const ch of v){let old=a[y][x];a[y][x++]=[ch,c,h??old[2],+b,id||old[4]]}return x
 }
 function right(y,str,c,b=0,h=null,id='',x=74){return put(x-str.length,y,str,c,b,h,id)}
 function band(y,x=2,w=72,h=navy,id=''){for(let i=x;i<x+w;i++)a[y][i]=[' ',fg,h,0,id]}
 function hair(y){put(2,y,'─'.repeat(72),rule)}
 function box(y,z,c,h,x=2,w=72){
  put(x,y,'╭'+'─'.repeat(w-2)+'╮',c);
  for(let i=y+1;i<z;i++){put(x,i,'│',c);band(i,x+1,w-2,h);put(x+w-1,i,'│',c)}
  put(x,z,'╰'+'─'.repeat(w-2)+'╯',c)
 }
 function button(x,y,v,id,on=false,color=sky){return put(x,y,' '+v+' ',on?base:color,1,on?color:navy,id)+1}
 // Offsets refer to the full input, including when the preview wraps or clips.
 function markWords(x,y,text,words,offset,width,selected=false,composer=false){
  const lower=text.toLowerCase();
  for(const word of words){
   for(let i=lower.indexOf(word);i!==-1&&i<offset+width;i=lower.indexOf(word,i+1)){
    const from=Math.max(i,offset),to=Math.min(i+word.length,offset+width);
    if(to>from)put(x+from-offset,y,text.slice(from,to),selected?base:mint,1,selected?mint:composer?null:pine)
   }
  }
 }
 const clip=(v,n)=>v.length<=n?v:v.slice(0,n-1)+'…';
 const cur=s.list.find(x=>x.id===s.active),list=results(s),v=selected(s),mono=s.min;
 const live=options[choice(s)],percent=Math.round((cur.pct||0)*100/live.cap);
 const run=x=>x.status==='Running',icon=x=>run(x)?mono?'›':spinner[(s.t+x.id)%10]:x.parent!=null?'└':'✓';
  function transcript(){
  const j=cur.job,turn=cur.turns.length-(s.scroll||0),record=cur.turns[turn-1];
  if(!record||(!j&&!s.scroll&&!record[0].includes('\n')))return;
  for(let y=3;y<18;y++)band(y,2,72,base);
  const [q,r]=record;
  const selectedJob=cur.runs?.[turn],past=!!s.scroll;
  const row=(y,label,text,tone=dim)=>{put(2,y,label,tone,1);put(12,y,clip(text,61),fg)};
  function denial(y,job){
   const id='whyBlocked:'+job.denial;
   band(y,2,72,wine,id);put(3,y,'× zcage',red,1);
   put(13,y,'Blocked '+netTarget+(job.blocks>1?' ×'+job.blocks:'')+(job.stuck?' · Cache miss':job.offline?' · Offline retry':''),fg);
   right(y,'Ctrl+K X Why',amber,1,null,id,73)
  }
  const prompt=promptRows(record,61);
  if(prompt.length>1){
   const start=past?5:3;
   if(past){put(2,3,'Turn '+turn+' / '+cur.turns.length,sky,1);right(3,'End  Latest',mint,1,null,'End')}
   put(2,start,'› You',sky,1,null,'viewPrompt');
   prompt.slice(0,6).forEach((line,i)=>put(12,start+i,line.text,fg,0,null,'viewPrompt'));
   let y=start+Math.min(6,prompt.length);
   if(prompt.length>6)put(12,y++,'+ '+(prompt.length-6)+' more lines   Ctrl+K T Expand',purple,1,null,'viewPrompt');
   if(selectedJob?.blocks)denial(y++,selectedJob);
   if(selectedJob?.files.length)row(y++,'◇ Files',fileLabels(selectedJob.files),purple);
   if(!past){
    const ops=evidence(s),i=s.openRow>=0?s.openRow:ops.length-1;
    if(ops.length&&ops[i])put(3,y++,clip('◇ '+ops.length+(ops.length===1?' operation · ':' operations · ')+ops[i][0]+' '+ops[i][1]+' · '+ops[i][2],68),dim,0,null,'evidence:'+i);
    if(j?.steers?.length)put(3,y++,'› Steered · '+clip(j.steers.at(-1),55),purple)
   }
   row(Math.min(16,y+1),'✻ zrig',r,mint);
   if(past)put(2,16,'PgUp Earlier    PgDn Later',dim);
   return
  }
  if(past){
   put(2,4,'Turn '+turn+' / '+cur.turns.length,sky,1);right(4,'End  Latest',mint,1,null,'End');
   row(6,'› You',q,sky);if(q.length>61)put(12,7,clip(q.slice(60),61));
   row(9,'✻ zrig',r,mint);if(r.length>61)put(12,10,clip(r.slice(60),61));
   let y=12;if(selectedJob?.blocks)denial(y++,selectedJob);
   for(const ev of cur.switches||[])if(ev.turn===turn&&y<16)put(4,y++,'◇ '+ev.from+' → '+ev.to+' · '+ev.reason,dim);
   if(selectedJob?.approval&&!selectedJob.automatic)put(4,y++,'◇ '+selectedJob.approval,amber);
   if(selectedJob?.files.length)put(4,y,clip('Files · '+fileLabels(selectedJob.files),68),purple);
   put(2,16,'PgUp Earlier    PgDn Later',dim);return
  }
  const evs=(cur.switches||[]).filter(e=>e.turn>=turn-1).slice(-2);
  let y=3;
  if(cur.taskAt===turn-1){put(3,y++,clip('◆ Task '+cur.taskNo+(cur.fresh?' · Fresh context':' · Continuing context')+(cur.cx?(cxTask(cur).auto?' · Auto · ':' · ')+cxTask(cur).name:''),68),mint,1,null,'tasksPanel')}
  else if(turn>1&&evs.length<2)row(y++,'✻ zrig',cur.turns[turn-2][1],dim);
  row(y++,'› You',q,sky);
  if(j.explorer)put(3,y++,'◇ Explorer · '+j.explorer,sky,1,null,'F6');
  if(j.blocks)denial(y++,j);
  if(j.files.length)put(12,y++,clip('Attached · '+fileLabels(j.files),61),purple);
  for(const e of evs)put(3,y++,'◇ '+e.from+' → '+e.to+' · '+e.reason,e.back?mint:purple);
  if(j.approval&&!j.automatic)put(3,y++,'◇ '+j.approval+' · src/report/csv.rs',amber);
  if(j.answer)put(3,y++,clip('› Answer · '+j.answer,65),purple);
  if(j.steers.length)put(3,y++,clip('› Steered · '+j.steers.at(-1),66),purple);
  const ops=evidence(s),fold=j.state==='done'&&s.openRow<0&&!j.fail;
  const room=Math.max(1,15-y),start=Math.min(Math.max(0,ops.length-room),s.openRow<0?ops.length:Math.max(0,s.openRow-1));
  if(fold){
   const i=Math.max(0,ops.length-1);
   put(3,y,'✓',mint,1);put(6,y,ops.length+' operations · '+(j.approval==='Denied'?'No edit':j.kind==='fix'?'1 file changed':'Read only'),dim,0,null,'evidence:'+i);
   const rec=v.proofs?.[j.taskId];if(rec)put(39,y,'F9 '+clip(rec.check,15),mint,1,null,'F9');
   right(y++,s.recall?'Inspect':'↓ Inspect',sky,0,null,'evidence:'+i)
  }else ops.slice(start,start+room).forEach(([label,what,result,elapsed],i)=>{
   const id='evidence:'+(i+start),on=i+start===s.openRow,live=result.includes('/')||result==='Running';
   const tone=live?sky:/fail/i.test(result)?red:result==='Stopped'?amber:mint;
   band(y,2,72,on?sea:base,id);
   put(3,y,on?'❯':live?mono?'›':spinner[s.t%10]:tone===red?'×':tone===amber?'■':'✓',tone,1);
   put(6,y,label,fg,1);put(16,y,what,on?sky:dim);right(y,result,tone,0,null,id,62);right(y,elapsed,dim,0,null,id,73);y++
  });
  if(j.state==='running'&&j.clock>=36&&s.stage===0&&y<15){
   const total=Math.floor(s.passed*30/24);put(16,y,'█'.repeat(total),sky);put(16+total,y++,'░'.repeat(30-total),rule)
  }
  row(Math.min(15,y+1),'✻ zrig',r,mint);
  if(s.openRow>=0)right(16,'Enter Evidence    Esc Back',sky,1,null,'Enter')
 }
 function enrich(){
  const waiting=s.waiting,held=cur.held&&cur.queue.length;
  if(cur.queue.length&&!stopped(s)){
   band(17,2,72,base);put(2,17,held?'◇ Held':'› Next '+cur.queue.length,purple,1);
   const fileCount=cur.queueFiles?.[0]?.length||0;
   put(13,17,clip(cur.queue[0],(held?30:41)-(fileCount?6:0)),fg);
   if(fileCount)put(held?39:50,17,' '+fileCount,purple);
   if(held)put(45,17,'Ctrl+K H Run',mint,1,null,'runHeld');
   right(17,'Ctrl+K E Edit',purple,1,null,'editQueue')
  }
  if(!waiting&&!stopped(s)&&!cur.pending&&!cur.transitionTicks&&!currentAlert(s)&&!s.compactTicks&&!s.notice&&cur.temporary==null){
   const tone=run(cur)?sky:mint;
   band(18,2,72,base);
   if(!mono)for(let i=0;i<10;i++)put(2+i,18,blocks[Math.round(3.5+3.3*Math.sin(.71*i+(run(cur)?s.t*.39:7)))],tone);
   put(mono?2:14,18,run(cur)?'Running':'Ready',tone,1);
   if(cur.job&&run(cur))put(mono?13:24,18,Math.floor(cur.job.clock/8)+'s',dim);
   if(s.openRow>=0)right(18,'↑ ↓ Select    Enter Evidence    Esc Back',dim);
   else if(run(cur)){
    put(34,18,'↑ Recall',dim,0,null,'ArrowUp');
    put(45,18,'/stop',dim,0,null,'reviewStop');right(18,steerLabel(cur),dim,0,null,'steerNow')
   }else right(18,cur.job?'↑ Recall  ↓ Inspect  @ Files  / Commands':'↑ Recall    @ Files    / Commands',dim)
  }
  if(cur.files?.length){
   const y=waiting||cur.queue.length?16:17;
   attachmentStrip(s,cur,y,{band,put,right,clip})
  }
 }

 function main(draft){
  put(2,0,cur.root,fg,1);put(17,0,' '+clip(cur.ref,22),purple);put(43,0,s.identity,sky,1);right(0,'$'+cur.cost+' est.',dim);hair(1);
  put(2,2,'◆ '+clip(cur.title,48),sky,1);const paused=stopped(s)||cur.pending||cagePaused(cur);
  right(2,cur.ex?.sim?cur.ex.phase:paused?'Paused':s.waiting?'Needs you':run(cur)?'Running':'Ready',paused||s.waiting||cur.ex?.hold?amber:mint);
  if(cur.parent!=null)put(2,3,'Branched from '+clip(s.list.find(x=>x.id===cur.parent).title,36)+' · turn '+cur.point,purple)
  const vis=cur.turns.slice(cur.taskAt!==undefined&&cxPref(cur,'collapse')?Math.max(cur.taskAt,cur.turns.length-(draft?1:3)):draft?-1:-3);
  vis.forEach(([q,reply],i)=>{
    const turn=cur.turns.length-vis.length+i+1;
    const event=!draft&&cur.switches?.find(e=>e.turn===turn);
    const expanded=cur.switches?.some(e=>e.prior&&e.turn>=turn&&e.turn<cur.turns.length);
    const y=(draft?4:5)+4*i-(!draft&&expanded&&cur.parent==null?1:0);
    const say=(row,text)=>{put(2,row,'✻ zrig',mint,1);put(12,row,clip(text,61))};
    put(2,y,'› You',sky,1);put(12,y,clip(q,61));
    if(!event){say(y+1,reply);if(!draft&&cur.kbEvents?.[turn])put(12,y+2,clip('◇ Skill · '+cur.kbEvents[turn],58),purple,0,null,'kbDemo:skills');return}
    const tone=event.back?mint:purple;
    let line=y+1;
    if(event.prior){say(line++,event.prior)}
    const x=put(3,line,'◇ ',tone);
    const end=put(x,line,event.from+' → '+event.to,dim);
    put(end,line,' · '+event.reason,dim);
    if(reply!==event.prior&&reply)say(line+1,reply)
  });
  if(!draft){
   if(cur.taskAt!==undefined){
    const n=cur.turns.length-cur.taskAt;if(n<=2){
    const y=n===0?15:16-4*n;
    hair(y);put(4,y,' ◆ Task '+cur.taskNo+' ',mint,1,base);
    if(cur.cx)put(38,y,clip((cxTask(cur).auto?'Auto · ':'')+cxTask(cur).name,32),purple,1,base);
    put(16,y,cur.fresh?' Fresh context ':' Continuing with previous context ',sky,1,base);
    if(!n){
     band(16,2,72,base);
     put(4,16,cur.cxResumed?'Resumed earlier task · /tasks for history':cur.fresh?'The model starts without earlier messages.':'Earlier turns remain in context.',dim);
     if(!cur.cxResumed)right(16,'/undotask ',dim,0,null,'undoBoundary');
    }
    }
   }
  }
  if(!draft&&cur.id===1&&cur.taskAt===undefined&&cur.turns.length===3){

   if(Object.keys(s.halts).length)put(2,cur.switches?.length?17:15,'■ Stopped by you · '+Object.keys(s.halts).map(i=>delegation[i].name).join(' · '),amber);

  }
  if(!draft&&cur.id===0&&!cur.job&&cur.status==='Running'){
   put(3,13,'✓',mint);put(6,13,'Replay',fg,1);put(17,13,'Run regression tests',dim);right(13,'24 passed',mint,0,null,'',60);right(13,'12.0s',dim,0,null,'',70);
   put(3,14,icon(cur),sky);put(6,14,'Build',fg,1);put(17,14,'Build release binary',dim);right(14,'Compiling',sky,0,null,'',60);right(14,'13.8s',dim,0,null,'',70);
  }
  if(!draft&&(s.scroll||cur.taskAt!==cur.turns.length))transcript();
  if(!draft&&(cur.queue.length||cur.steer)&&!cur.job&&!s.scroll){put(2,17,cur.queue.length?'› Next':'› Steered',purple);put(14,17,clip(cur.queue.at(-1)||cur.steer,58))}
  if(!draft){put(2,18,run(cur)?icon(cur)+' Running':'✓ Ready',mint,1);right(18,run(cur)?steerLabel(cur):sendKey(cur)+' Send',dim,0,null,run(cur)?'steerNow':sendKey(cur))}
  if(!draft){
   if(cur.cx?.last&&cur.compacted&&!s.compactTicks&&!s.notice&&!s.scroll&&!s.waiting&&!cur.queue.length&&!cur.files?.length){put(3,17,'◇ Context compacted · '+Math.round(cur.before)+'k → '+compactions(cur).find(e=>e.id===cur.cx.last)?.after+'k · F6 H',purple,1,null,'meter')}
   if(s.compactTicks>0&&cur.compacted&&!s.notice&&!stopped(s)&&!cur.pending){
    put(15,18,'✓ Compacted',mint,1,null,'meter');
    put(28,18,Math.round(cur.before)+'k → '+Math.round(cur.pct)+'k',sky,1,null,'meter');
    put(42,18,'F6 Usage',dim,0,null,'meter')
   }
   if(stopped(s)){
    band(16,2,72,wine);band(17,2,72,wine);
    put(3,16,'◇ '+accounts[live.p][0]+' usage limit reached',amber,1);
    right(16,'Reset in '+remainingSecs(s)+'s ',fg);
    put(3,17,cur.pending?'This turn will resume automatically when the limit resets.':'This account is unavailable until the limit resets.',fg);
    band(18,2,72,base);put(2,18,'Paused',amber,1);
    put(14,18,fallbackProblem(s,cur,cur.backup)||'Waiting for reset',dim,0,null,'fallbackDemo');
    right(18,'Auto-resume',mint,1)
   }else if(cur.transitionTicks>0){
    band(18,14,42,base);
    const tone=cur.temporary!=null?purple:mint;
    put(14,18,' ✓ '+cur.transition+' ',tone,1,cur.temporary!=null?plum:pine,'limitsDemo')
   }else if(cur.temporary!=null&&!currentAlert(s)){
    band(18,14,42,base);
    put(14,18,s.limited>=0?'Fallback · primary resets in '+remainingSecs(s)+'s':'Fallback · primary ready next turn',purple,1,null,'limitsDemo')
   }else if(current(s).pending){band(18,2,72,base);put(2,18,'Paused · '+live.name,amber,1);right(18,'Enter Resume',sky,1,null,'Enter')}
   else if(currentAlert(s)){
    const {p,w,level}=currentAlert(s),name=w===s.quota[p][0]?'5h':'Weekly';
    const msg=(level===2?'! ':'◇ ')+name+' · '+w.left+'% left · resets in '+w.reset;
    put(14,18,msg,warnColor(level,fg),1,null,'limitsDemo');
    put(54,18,'F6',sky,1,null,'limitsDemo')
   }
   else if(s.notice){band(18,2,72,base);put(2,18,'✓ '+s.notice,mint,1);right(18,run(cur)?steerLabel(cur):sendKey(cur)+' Send',dim)}
  }
  if(!draft)enrich();
  const c=draft?rule:run(cur)?sky:mint;
  if(mono){hair(19);hair(22)}else box(19,22,c,draft?navy:run(cur)?sea:pine);
  put(4,20,'❯',c);const off=Math.max(0,cur.cursor-44);
  put(6,20,cur.draft.slice(off,off+46)||' Ask zrig…',draft||!cur.draft?dim:fg);
  if(draft)right(20,cur.draft?'Draft saved ':'Editing off ',dim,0,null,'',72);
  else{put(6+cur.cursor-off,20,cur.draft[cur.cursor]||' ',base,0,sky);button(58,20,stopped(s)?'F7 Switch':current(s).pending?'Resume Enter':sendLabel(cur),stopped(s)?'F7':sendKey(cur),!stopped(s)&&!!cur.draft,sky)}
  const level=accountLevel(s,live.p);
  put(5,21,'◆',mint);put(7,21,live.name+' ▾',stopped(s)?red:warnColor(level,fg),1,null,'F7');put(23,21,effort(s,live.id)+' ▾',purple,1,null,'effort');put(32,21,'◇ '+permissions[cur.permission||0]+' ▾',amber,0,null,'permission');
  contextMeter()
 }
 function contextMeter(){
  const color=percent>=100?red:percent>=90?amber:percent>=75?sky:mint;
  {const n=Math.min(8,Math.max(percent>0?1:0,Math.round(percent*.08)));put(48,21,'█'.repeat(n),color,1,null,'meter');put(48+n,21,'░'.repeat(8-n),rule,0,null,'meter');put(58,21,percent+'% context ▾',color,1,null,'meter')}
 }
 const active=s.overlay==='rename'?'more':s.overlay||(s.confirm?'history':s.mode);
 function strip(y,loud,focused){
  band(y,0,W,navy);
  const tags=['?','Go','Hist','Subs','Out','Use','AI','More','Evidence','Exec'];
  let span=41+tags.join('').length;
  for(const i of [6,5,4,9,1,2,3,0]){const d=labels[i].length-tags[i].length;if(span+d<=W){span+=d;tags[i]=labels[i]}}
  let x=Math.floor((W-span)/2);
  for(let i=0;i<10;i++){
   const k='F'+(i+1),on=views[i]===focused,tag=' '+tags[i]+' ';
   const disabled=s.confirm&&i!==0;
   const keyColor=s.prefix?amber:on?mint:sky;
   x=put(x,y,k,disabled?dim:loud||on?base:keyColor,1,disabled?navy:loud||on?keyColor:navy,disabled?'':k);
   x=put(x,y,tag,disabled?rule:on?base:loud?fg:dim,on,on?mint:loud?sea:navy,disabled?'':k)
  }
  if(x>W)throw Error('Width '+x)
 }
 function frame(title,info='',edge=mint){
  main(true);
  for(let y=3;y<=18;y++)band(y,0,76,base);
  put(2,3,'✻ zrig',mint,1);
  put(12,3,clip(cur.turns.at(-1)?.[1]||'Ready for a new prompt.',61),fg);
  for(const row of [0,2,3,20,21])for(const cell of a[row]){
   cell[1]=cell[1]===fg?dim:cell[1]===rule?rule:muted;
   cell[3]=0;cell[4]='';
   if(cell[2]===navy)cell[2]=base
  }
  box(5,17,edge,night);
  put(4,5,' '+title+' ',edge,1,base);
  if(info)right(5,' '+clip(info,Math.max(10,62-title.length))+' ',dim,0,base,'',72)
 }
 const end=(y,t,c=dim,id='')=>right(y,t,c,0,null,id,71);
 const hint=(nav,action='',bind='Enter',back='Esc Back',tint=mint)=>{
  put(5,16,nav,dim);
  if(action)put(Math.max(20,9+nav.length),16,action,tint,1,null,bind);
  end(16,back,dim,'Escape')
 };
 function field(text,placeholder,status){
  put(5,6,'',sky,1);const x=8;put(x,6,text||' '+placeholder,text?fg:dim);
  put(x+text.length,6,' ',base,0,sky);end(6,status)
 }
 function line(y,on,id,wide=68,color=cursorBG){
  band(y,4,wide,on?color:night,id);put(4,y,on?'❯':' ',sky,1)
 }
 const head=clip(cur.title,37);
 function renderLines(doc,layout,first,top,height,x,readonly=false){
  for(let n=0;n<height;n++){
   const ln=first+n,line=layout.rows[ln];if(!line)break;
   const y=top+n;
   put(x,y,line.text,fg);
   for(const m of line.text.matchAll(/(?:^|\s)(@(?:"[^"]+"|\S+))/g))
    put(x+m.index+m[0].length-m[1].length,y,m[1],sky,1);
   if(!readonly)for(let j=0;j<line.points.length;j++){
    const p=line.points[j],next=line.points[j+1];
    for(let col=p.x;col<(next?.x??Math.min(p.x+1,x===8?64:50));col++)a[y][x+col][4]='caret:'+p.pos
   }
   for(const chip of line.chips||[])put(x+chip.x,y,chip.label,purple,1,plum,'chip:'+chip.index);
   if(ln===layout.line&&!readonly)put(x+layout.x,y,line.text[layout.x]||' ',base,1,mint);
   for(const m of line.clusters||[]){
    const cell=a[y][x+m.x];cell[0]=m.glyph;
    if(m.cells===2){cell[5]=2;a[y][x+m.x+1]=['',...cell.slice(1,5)]}
   }
  }
 }
 function tokenInfo(text){
  const n=estimated(text)+attachmentTokens(cur.files),over=n>0&&n+(cur.pct||0)*1000>=live.cap*10*prefValue(cur,'context.warning');
  return {value:'~'+n.toLocaleString('en-US')+' tokens'+(over?' · Context limit near':''),over,n}
 }
 function drawComposer(){
  const layout=draftLayout(cur,50),count=layout.rows.length,visible=Math.min(5,count);
  const top=20-visible+1,first=Math.min(Math.max(0,layout.line-visible+1),count-visible);
  const tone=run(cur)?sky:mint,bg=mono?base:run(cur)?sea:pine;
  const activePaste=cur.folds?.length,info=tokenInfo(cur.draft);
  if(count===1&&!layout.rows[0].clusters&&!activePaste&&!/(^|\s)@/.test(cur.draft)&&info.n<100&&!info.over&&!s.draftIssue){
   if(cur.draft&&!s.waiting&&!stopped(s)&&!cur.pending&&!cur.transitionTicks&&!s.notice)
    put(5,19,' Ctrl+X Editor ',dim,0,base,'editor');
   return
  }
  // Move the queue, attachments and attention strip up together.
  const extra=visible-1;
  if(extra){
   const statusStart=stopped(s)||cur.files?.length&&(cur.queue.length||s.waiting)?16:
     s.waiting||cur.files?.length||cur.queue.length?17:18;
   for(let y=statusStart;y<=18;y++)a[y-extra]=a[y].map(cell=>cell.slice());
   for(let y=top-1;y<=20;y++)band(y,0,76,base)
  }
  if(mono){hair(top-1);hair(22);for(let y=top;y<=20;y++)band(y,2,72,base)}
  else{
   for(let y=top;y<=20;y++){
    band(y,3,70,bg,'draft');put(2,y,'│',tone);put(73,y,'│',tone)
   }
   put(2,top-1,'╭'+'─'.repeat(70)+'╮',tone)
  }
  put(5,top-1,' Ctrl+X Editor ',dim,0,base,'editor');
  if(activePaste&&!(info.over&&info.value.length>31))put(22,top-1,' Ctrl+K P Paste ',purple,1,base,'editPaste');
  if(s.draftIssue)right(top-1,' Draft not saved ',amber,1,base,'',71);
  else if(info.n>=100||info.over||activePaste)right(top-1,' '+info.value+' ',info.over?amber:sky,1,base,'',71);
  put(4,top,'❯',tone,1);renderLines(cur,layout,first,top,visible,6);
  if(visible>=2)right(top,(layout.line+1)+' / '+count,dim,0,null,'editor',71);
  if(count>visible)for(let n=0;n<visible;n++)put(72,top+n,n===Math.round(first/(count-visible)*(visible-1))?'█':'│',tone);
  const blocked=stopped(s);
  button(58,20,blocked?'F7 Switch':cur.pending?'Resume Enter':sendLabel(cur),blocked?'F7':sendKey(cur),true,tone)
 }
 function drawEditor(){
  const doc=s.editor,layout=draftLayout(doc,64),count=layout.rows.length,height=17;
  const color=doc.readonly?sky:doc.fold?purple:mint,info=tokenInfo(doc.draft);
  if(!doc.readonly)doc.topLine=Math.max(0,Math.min(count-height,Math.max(layout.line-height+1,Math.min(doc.topLine,layout.line))));
  const first=doc.topLine;
  box(0,22,color,night,1,74);
  put(3,0,' '+(doc.readonly?'Submitted prompt':doc.fold?'Edit paste':'Draft editor')+' ',color,1,base);
  right(0,' '+s.identity+' · '+cur.root+' ',dim,0,base,'',73);
  put(4,1,clip(cur.title,39),fg,1);
  right(1,(doc.readonly?first+1:layout.line+1)+' / '+count+' rows',dim,0,null,'',72);
  for(let i=0;i<height&&first+i<count;i++){
   const on=!doc.readonly&&first+i===layout.line;
   if(on)band(i+2,2,71,cursorBG);
   put(2,i+2,String(first+i+1).slice(-4).padStart(4),on?color:dim);
   put(6,i+2,'│',rule)
  }
  renderLines(doc,layout,first,2,height,8,doc.readonly);
  if(count>height)for(let i=0;i<height;i++)put(73,i+2,i===Math.round(first/(count-height)*(height-1))?'█':'│',color);
  band(19,3,70,navy);
  put(4,19,doc.draft.length.toLocaleString('en-US')+' chars',dim);
  right(19,info.value,info.over?amber:sky,1,null,'',72);
  if(doc.readonly){put(4,21,'↑ ↓ Scroll    PgUp PgDn Page    Home End',dim);end(21,'Esc Back',color,'Escape')}
  else{
   put(4,20,s.draftIssue?'Draft recovery unavailable':'Ctrl+A/E Line    Alt+B/F Word    Ctrl+Z Undo    Alt+Z Redo',s.draftIssue?amber:dim);
   put(4,21,'Enter New line',sky,1,null,'newline');put(25,21,'Ctrl+X Apply',color,1,null,'saveEditor');end(21,'Esc Cancel',dim,'Escape')
  }
 }
 if(active==='editor'){drawEditor();strip(H-1,false,active);return a}
 if(s.gate!=='open'){
  if(s.gate==='exit'){
   put(2,1,cur.root,purple,1);put(14,1,'❯',mint);put(16,1,'zrig',fg);
   put(2,2,s.exited?'Session ended.':'Exited without trusting this repository.',dim);
   put(2,4,cur.root,purple,1);put(14,4,'❯',mint);put(16,4,' ',base,0,mint);button(2,7,'Restart demo','restart',true,sky);return a
  }
  const rich=!s.min&&s.scene==='horizon';
  if(rich){
   for(let r=0;r<6;r++)band(r,2,72,base,s.graphics===false||apStyle(s).mono||apGet(s,'glyphs')==='ASCII'?'asciiSky':'skyline');
   if(s.graphics===false||apStyle(s).mono||apGet(s,'glyphs')==='ASCII')mountainText(put,s.starPhase);
   hair(6);
  }else{
   put(2,1,'✻ zrig',mint,1);put(11,1,'Zestful Agents',dim);hair(2)
  }
  const row=rich?8:6;
  put(2,row,'◇',amber,1);put(4,row,s.trustHelp?'About repository trust':'Do you trust this repository?',fg,1);
  band(row+2,2,72,wine);
  put(2,row+2,'│',amber,1);put(4,row+2,'/Users/alex/dev/zrig',amber,1);
  if(s.trustHelp){
   put(4,row+4,'Trust applies only to this repository on this machine.',fg);
   put(4,row+5,'Other repositories still need your permission.',fg);
   put(4,row+7,'If you are unsure who controls these files, exit and',dim);
   put(4,row+8,'review them before continuing.',dim);
   button(4,row+11,'Esc  Back','Escape',true,sky)
  }else{
   put(4,row+3,'main · AGENTS.md · .zrig/config.toml · sample checkout',dim);
   put(4,row+4,'zrig can read files and load project settings here.',fg);
   put(4,row+5,'Agents can edit files and run commands within zcage limits.',fg);
   put(4,row+7,'Your approval rules still apply.',dim);
   put(4,row+8,'zrig will remember this choice for this repository only.',dim);
   button(4,row+11,'Y  Trust repository','trustNow',true,amber);
   button(28,row+11,'R Restricted','r',false,sky);button(49,row+11,'N Exit','n',false,fg);
   put(4,row+9,'T Session only · Provider and plugin approvals stay separate.',dim);
   if(s.hint)put(4,row+13,'Press Y to trust this repository or N to exit.',amber)
  }
  put(2,23,'F1 Help',sky,1,null,'F1');
  return a
 }

 if(!s.overlay&&s.confirm&&v){
  frame('F3  Branch conversation','Turn '+(s.turn+1)+' of '+v.turns.length);
  put(5,7,clip(v.title,62),sky,1);
  const [q,r]=v.turns[s.turn];
  put(5,9,'› You',sky,1);put(14,9,clip(q,56),fg);put(5,10,'✻ zrig',mint,1);put(14,10,clip(r,56),fg);
  put(5,12,'The branch includes everything through this turn.',fg);
  put(5,13,'The original keeps its draft and later turns. Files stay as-is.',dim);
  put(5,16,'← → Turn',sky,1);put(19,16,'Enter Create branch',mint,1,null,'Enter');end(16,'Esc Cancel',dim,'Escape')
 }else if(active==='clearHistory'){
  frame('Clear input history?',s.identity+' · '+cur.root,amber);
  put(6,8,'Remove all prompts and commands from ↑ and Ctrl+R?',fg,1);
  put(6,10,'This includes saved inputs, even when saving is off.',fg);
  put(6,11,'Transcripts, queued work and drafts stay intact.',dim);
  put(6,13,s.clearError?'Could not clear history. Check local storage.':'This cannot be undone.',s.clearError?red:amber,1);
  put(6,16,'Y Clear history',amber,1,null,'confirmClear');end(16,'Esc Cancel',mint,'Escape')
 }else if(active==='inputSearch'){
  const {query,words,items,index}=s.inputSearch,count=items.length,selected=items[index];
  const start=Math.max(0,Math.min(index-2,count-5));
  frame('Ctrl+R  Search inputs',s.identity+' · '+cur.root);
  field(query.length>43?'…'+query.slice(-42):query,'All words, any order…',
   count>5?(start+1)+'–'+(start+5)+' / '+count:count+(count===1?' match':' matches'));
  const undo=pendingRemoval(s,repository(s));
  if(s.inputSearch.error)put(5,7,s.inputSearch.error,red,1);
  else if(undo){
   band(7,4,68,navy);
   put(5,7,'Removed from input history',amber,1);
   end(7,'Ctrl+Z Undo  '+Math.ceil((undo.until-Date.now())/1000)+'s',mint,'undoInput')
  }else if(s.inputSearch.restored)put(5,7,'✓ Input restored',mint,1);
  items.slice(start,start+5).forEach(({text,command},i)=>{
   const n=start+i,on=n===index,y=8+i,lower=text.toLowerCase();
   // Include the first occurrence of each term when they fit on one line.
   const positions=words.map(word=>lower.indexOf(word));
   const pos=words.length?Math.min(...positions):0;
   const end=Math.max(0,...words.map((word,i)=>positions[i]+word.length));
   line(y,on,'match:'+n);put(7,y,command?'Command':'Prompt',command?purple:sky,on);
   const target=end-pos<=52?Math.max(pos-10,end-52):pos-10;
   const left=Math.max(0,Math.min(target,text.length-52)),width=left?52:53;
   if(left)put(17,y,'…',dim);
   const x=left?18:17;
   put(x,y,text.slice(left,left+width),on?fg:dim,on);
   if(text.length>left+width)put(70,y,'…',dim);
   markWords(x,y,text,words,left,width,on)
  });
  if(!count)put(6,9,query?'No matching inputs.':'No inputs yet for this agent and repository.',dim);
  if(selected){
   const text=selected.text;
   const first=text.length<=63?14:13;
   const startAt=text.length>189?Math.max(0,Math.min(text.length-189,text.toLowerCase().indexOf(words[0]||'')-30)):0;
   for(let i=0;i<3&&startAt+i*63<text.length;i++){
    band(first+i,4,68,navy);put(7,first+i,text.slice(startAt+i*63,startAt+i*63+63),fg);
    markWords(7,first+i,text,words,startAt+i*63,63)
   }
   put(5,first,'›',mint,1);
   put(5,16,'↑ ↓',dim);put(10,16,'Ctrl+R Older',sky,1,null,'search');
   put(24,16,'Enter Recall',mint,1,null,'Enter');put(38,16,'→ Edit',purple,1,null,'ArrowRight');
   put(46,16,'Del Remove',amber,1,null,'Delete')
  }
  end(16,'Esc Draft',dim,'Escape')
 }else if(active==='files'){
  drawFiles(s,{box,band,put,right,end,clip,line,frame,field,button,main,background(){
   if(home(s))startScreen(s,cur,{put,right,band,hair,box,clip,button});else main(false);
   for(let y=0;y<23;y++)for(const cell of a[y]){
    if(!['skyline','asciiSky'].includes(cell[4]))cell[4]='';
   }
   if(cur.files?.length)attachmentStrip(s,cur,19,{band,put,right,clip})
  }})
 }else if(active==='execution'||exRelated(s)){exDraw(s,{frame,line,put,end,clip,band})
 }else if(active==='proof'){pfDraw(s,{frame,line,put,end,clip,band})
 }else if(active==='setup'){
  obDraw(s,{frame,line,put,end,clip})
 }else if(active==='routing'){
  rtDraw(s,{frame,line,put,end,clip})
 }else if(active==='context'){
  cxDraw(s,{frame,put,line,end,clip})
 }else if(active==='knowledge'){
  kbDraw(s,{frame,put,band,field,line,end,clip})
 }else if(active==='extensions'){
  drawExtensions(s,{frame,put,band,field,line,end,clip})
 }else if(active==='settings'){
  drawSettings(s,{frame,line,put,end,band,clip,preview(key,val){
   const demo={...s,min:key==='appearance.style'?val==='Minimal':s.min,scene:key==='appearance.artwork'?val?'horizon':'plain':s.scene,graphics:key==='appearance.glyphs'?val==='ASCII'?false:s.store?.graphics??true:s.graphics};
   if(key==='appearance.animation')demo.motion=val;
   const saved=a.slice(5,18).map(r=>r.map(c=>c.slice()));
   for(let i=0;i<=22;i++)band(i,0,76,base);
   startScreen(demo,cur,{put,right,band,hair,box,clip,button});
   for(const row of a)for(const c of row)if(!['skyline','asciiSky'].includes(c[4]))c[4]='';
   for(let i=0;i<saved.length;i++)a[6+i]=saved[i]
  }});
 }else if(active==='permission'){
  drawPermissions(s,{frame,line,put,end,band,clip});
 }else if(active==='evidence'){
  const ops=evidence(s),i=Math.min(s.opIndex,ops.length-1),op=ops[i];
  frame('Operation '+(i+1)+' / '+ops.length,op?.[0]||'Activity');
  if(op){
   put(5,7,op[1],fg,1);end(7,op[2]+' · '+op[3],sky);
   op[4].slice(0,6).forEach((t,i)=>{
    const color=t.startsWith('-')?red:t.startsWith('+')?mint:dim;
    band(9+i,4,68,color===red?wine:color===mint?pine:night);put(6,9+i,clip(t,64),color)
   })
  }
  hint('← → Operation','Enter Back');put(38,16,'F5 Output',sky,1,null,'F5')
 }else if(active==='chat'){
  if(home(s))startScreen(s,cur,{put,right,band,hair,box,clip,button});else main(false);
  if(s.waiting){
   const ask=s.waiting==='ask',blocked=s.waiting==='blocked',col=ask?purple:amber;
   if(!stopped(s)){band(18,2,72,base);put(2,18,'◇ Needs you',col,1);right(18,steerLabel(cur),dim,0,null,'steerNow')}

   band(17,2,72,ask?plum:wine,'Tab');
   put(3,17,blocked?'◇ Needs input':ask?'◆ Answer needed':'◇ Approval needed',col,1);
   put(23,17,blocked?'Missing dependency':ask?'CSV quoting':'Edit src/report/csv.rs',fg);if(cur.queue.length)put(47,17,cur.queue.length+' queued',purple,1);end(17,ask?'Tab Answer':'Tab Review',col,'Tab')
  }
 }else if(active==='history'&&s.fromCompaction){
  const link=s.fromCompaction,entry=link.event,atCut=link.position===entry.source.turn;
  const rows=originalView(s);
  frame('F3  History',clip(cur.title,31));
  put(5,6,'Turn '+link.position+' / '+entry.source.turn,sky,1);
  put(22,6,'Compaction #'+entry.id,purple,1);
  end(6,checkpointStamp(entry),dim);
  put(5,7,'─'.repeat(66),rule);
  if(rows.length>6)end(7,' '+(link.top+1)+'–'+Math.min(link.top+6,rows.length)+' / '+rows.length,dim);
  rows.slice(link.top,link.top+6).forEach((r,i)=>{
   if(r.space)return;
   if(r.first||!i)put(5,8+i,r.who?'✻ zrig':'› You',r.who?mint:sky,1);
   put(14,8+i,r.text,fg);a[8+i].source={idx:r.idx,x:14,text:r.text}
  });
  put(5,14,'─'.repeat(66),rule);
  if(atCut&&rows.length<=link.top+6){
   put(6,14,' ◆ Compacted here ',purple,1,night);
   right(14,' '+entry.before+'k → '+entry.after+'k ',mint,1,night,'',70)
  }else if(!atCut)put(6,14,' Return to turn '+entry.source.turn+' › ',purple,1,night,'toBoundary');
  else put(6,14,' ↓ More ',sky,1,night,'ArrowDown');
  put(5,16,'← Earlier',link.position>1?sky:muted,0,null,'ArrowLeft');
  put(17,16,'Later →',atCut?muted:sky,0,null,'ArrowRight');
  if(rows.length>6)put(27,16,'↑↓ Scroll',dim);
  end(16,link.sub==='events'?'Esc Compactions':'Esc Summary',mint,'Escape')
 }else if(active==='quick'||active==='history'){
  const history=active==='history',total=list.length;
  frame(history?'F3  History':'F2  Switch session',history?'Conversation history':s.list.filter(run).length+' running');
  field(s.query,'Search sessions…',total+' / '+s.list.length);
  if(!history){put(8,7,'Session',dim);put(34,7,'Model',dim);put(51,7,'Status',dim);end(7,'Last')}
  const start=Math.max(0,Math.min(s.index-3,total-7));
  list.slice(start,start+7).forEach((item,i)=>{
   const y=8+i,on=s.index===i+start,id='row:'+(i+start);
   line(y,on,id,history?28:68);
   put(6,y,item===cur?'✓':run(item)?icon(item):' ',item===cur?mint:sky,1);
   put(8,y,clip(item.title,history?23:25),on?sky:fg,on);
   if(!history){
    const m=options[item.temporary??mainModel(s,item)];
    put(34,y,clip(m.name,16),on?fg:dim);
    put(51,y,run(item)?'Running':item===cur?'Current':item.status,run(item)?sky:item===cur?mint:dim);
    if(s.requests[item.id]?.waiting)put(60,y,'Needs',amber);else if(item.draft)put(60,y,'Draft',purple);end(y,item.age,dim,id)
   }
  });
  if(!total)put(5,9,'No sessions found. Edit your search to try again.',dim);
  if(history&&v){
   for(let y=8;y<15;y++)put(33,y,'│',rule);
   put(35,8,v.turns.length?'Turn '+(s.turn+1)+' / '+v.turns.length:'New session',sky,1);end(8,clip(v.ref,17),purple);
   if(v.turns.length){
    const [q,r]=v.turns[s.turn];
    const ev=v.switches?.find(e=>e.turn===s.turn+1);
    if(ev){
     put(35,9,'› You',sky,1);put(35,10,clip(q,36),fg);
     put(35,11,'◇ '+ev.from+' → '+ev.to,ev.back?mint:purple);
     put(37,12,ev.reason,dim);
     put(35,13,'✻ zrig',mint,1);put(35,14,clip(r,36),fg)
    }else{
    put(35,9,'› You',sky,1);put(35,10,q.slice(0,36),fg);if(q.length>36)put(35,11,clip(q.slice(36),36),fg);
    put(35,12,'✻ zrig',mint,1);put(35,13,r.slice(0,36),fg);
    if(r.length>36)put(35,14,clip(r.slice(36),36),fg);
    else put(35,14,'F8 More',purple,0,null,'F8')
    }
   }
  }
  hint(history?'↑ ↓ Session   ← → Turn':'↑ ↓ Choose',v?'Enter Resume':'');
  if(history)put(33,16,'Tab Tasks',sky,1,null,'tasksPanel');
  if(!history&&v)put(40,16,'→ Preview',sky,0,null,'ArrowRight')
 }else if(active==='help'){
  frame('F1  Help','Keyboard shortcuts');
  const desc=['Show this reference','Find and resume a session','Preview turns or branch a conversation','Inspect work delegated in this session','Review command output','Check context, billing and limits','Switch model or adjust reasoning effort','Search built-in and plugin commands','Inspect outcomes and recovery','Manage execution limits and gates'];
  labels.forEach((label,i)=>{
   if(!label)return;
   const y=6+i;line(y,false,'F'+(i+1));put(5,y,'F'+(i+1),sky,1);put(10,y,label,fg,1);put(22,y,desc[i],dim)
  });
  put(5,16,'Ctrl+K 1–9,0',dim);put(20,16,'Q Appearance',sky,1,null,'appearanceDemo');put(35,16,'Ctrl+R Search',mint,1);put(50,16,'G Start',mint,1,null,'gettingStarted');end(16,'Esc Back',dim,'Escape')
 }else if(active==='more'){
  if(inlineMenu(s)){
   const args=slashArgs(s),rows=args?args.items:commands(s),count=rows.length,selected=rows[s.more];
   const size=Math.min(3,Math.max(1,count)),start=Math.max(0,Math.min(s.more-1,count-size));
   const top=14-size;
   if(home(s))startScreen(s,cur,{put,right,band,hair,box,clip,button});else main(false);
   if(home(s)){
    for(let y=mono?5:9;y<top;y++)band(y,0,W,base)
   }else{
    let last=16;
    while(last>3&&a[last].every(c=>c[0]===' '))last--;
    // Keep the newest transcript rows in view above the suggestions.
    const shift=Math.max(0,last-top+2);
    for(let y=3;y<top&&shift;y++)a[y]=a[y+shift]?.map(c=>c.slice())||a[y];
    band(top-1,0,W,base);
   }
   for(let y=0;y<top;y++)for(const cell of a[y]){
    cell[4]=['skyline','asciiSky'].includes(cell[4])?cell[4]:'';
    if(cell[1]===fg)cell[1]=dim;
   }
   for(let y=top;y<23;y++)band(y,0,76,base);
   box(top,18,purple,night);
   put(4,top,args?' /'+args.alias+' · '+args.label+' ':' Slash commands ',purple,1,base);
   if(count)right(top,' '+(start+1)+(size>1?'–'+(start+size):'')+' / '+count+' ',dim,0,base,'',72);
   rows.slice(start,start+size).forEach((row,i)=>{
    const index=i+start,on=index===s.more,y=top+i+1,bind='option:'+index;
    line(y,on,bind);
    if(args){
     if(row.current)put(6,y,'✓',mint,1);
     put(8,y,clip(row.name,row.meta?17:42),row.disabled?dim:on?sky:fg,1);
     if(row.meta)put(27,y,clip(row.meta,25),on?fg:dim);
     if(row.tail)end(y,row.tail,row.disabled||row.tail.startsWith('Failed')?amber:dim,bind);
     return
    }
    const [name,id,shortcut]=row;
    put(7,y,'/'+slashName(id),on?sky:purple,1);
    put(24,y,name,on?fg:dim,on);if(shortcut)end(y,shortcut,id==='replay'?amber:sky,bind)
   });
   if(!count)put(5,top+1,args?.empty||'No matching commands.',dim);

   band(15,4,68,navy);
   const hasArgs=selected&&!args&&slashName(selected[1])===s.term.toLowerCase()&&Object.hasOwn(argumentProviders,selected[1]);
   const help=args?selected?.note:hasArgs?({
    settings:'Space filters settings by name, category or purpose.',
    mcp:'Space shows simulation shortcuts. Enter opens MCP servers.',
    plugins:'Space shows add, import and update. Enter opens installed items.',
    config:'Space lists check, edit, export, path and reload.',
    set:'Space takes a key and value. Enter reviews the scope.',
    model:'Space shows models here. Enter opens F7.',
    rename:'Press Space and type a new title, or Enter to open Rename.',
    replay:'Space lists saved test runs. Enter opens the latest log.',
    recall:commandNote(s,'recall'),
    usage:'Space shows usage views here. Enter opens F6.',
    permission:'Space lists permission modes for this session.',
    effort:'Space lists effort levels for the current model.'
   })[selected[1]]:selected?commandNote(s,selected[1]):
    !s.term.includes(' ')?'Type another / for a path, or press Tab for literal text.':'';
   put(5,15,'›',selected?.[1]==='replay'||args?.alias==='replay'?amber:mint,1);
   put(7,15,help?clip(help,63):'Tab inserts the slash and text into your draft.',fg);
   if(count>1)put(5,17,'↑ ↓ Choose',dim);
   if(commandCompletion(s,selected,args)!==null)put(17,17,'→ Complete',sky,1,null,'ArrowRight');
   if(selected&&!selected.disabled)put(29,17,'Enter '+(args?.verb||'Run'),mint,1,null,'Enter');
   put(43,17,'Tab Insert as text',purple,1,null,'literal');end(17,'Esc Back',dim,'Escape');
   if(mono){hair(19);hair(22)}else box(19,22,purple,plum);
   const visible=s.term.length>50?'…'+s.term.slice(-50):'/'+s.term;
   put(4,20,'❯',purple,1);put(6,20,visible,fg,1);
   if(args&&s.term.length<=50)put(6,20,'/'+s.term.split(' ')[0],purple,1);
   put(6+visible.length,20,' ',base,0,purple);
   right(20,cur.draft?'Draft saved  ':'Command  ',dim,0,null,'',72);
   put(5,21,'◆',mint);put(7,21,live.name+' ▾',dim);put(23,21,effort(s,live.id)+' ▾',dim);
   put(32,21,'◇ '+permissions[cur.permission||0]+' ▾',dim);
   contextMeter()
  }else if(s.overlay==='rename'){
   frame('F8  Rename session',head);
   put(5,8,'New session name',fg,1);band(10,4,68,navy);
   put(6,10,s.title||' Type a name…',s.title?fg:dim);
   put(6+s.title.length,10,' ',base,0,mint);
   put(5,16,'Enter Save',mint,1,null,'Enter');end(16,'Esc Cancel',dim,'Escape')
  }else{
   const results=commands(s),size=5;
   const start=Math.max(0,Math.min(s.more-Math.floor(size/2),results.length-size));
   const selected=results[s.more];
   frame('F8  More','All commands');
   const count=results.length;
   field(s.term,'Find a command…',count>size?(start+1)+'–'+(start+size)+' / '+count:count+(count===1?' match':' matches'));
   results.slice(start,start+size).forEach(([name,alias,key],i)=>{
    const y=8+i,on=i+start===s.more,id='option:'+(i+start);
    line(y,on,id);
    put(7,y,name,on?sky:fg,on);
    put(42,y,'/'+slashName(alias),purple);
    if(key)end(y,key,alias==='replay'?amber:sky,id)
   });
   if(!count)put(5,9,'No matches. Try a command, shortcut or plugin name.',dim);
   if(selected){
    band(14,4,68,navy);
    put(5,14,'›',selected[1]==='replay'?amber:mint,1);
    put(7,14,clip(commandNote(s,selected[1]),63),fg)
   }
   hint('↑ ↓ Choose',count?'Enter Run':'');
  }
 }else if(active==='usage'){
  const role=clip(cur.title,28),num=x=>Math.round(1000*x).toLocaleString('en-US');
  const policies=['Auto','Ask first','Manual'];
  const page=(title,extra,col=mint)=>frame(title,extra,col);
  const events=compactions(cur);
  const calls=toolCalls(cur,s.tab),types=[sky,purple,sky,mint];
  const fmt=n=>n.toLocaleString('en-US');
  if(s.sub==='backup'||s.sub==='backupConfirm'){
   const list=backupList(s),id=list[s.backupIndex],chosen=options[id],primary=options[mainModel(s,cur)];
   if(s.sub==='backup'){
    page('F6  Fallback model','This session');
    put(5,6,'If '+primary.name+' reaches its limit',fg,1);
    list.forEach((mid,i)=>{
     const y=8+i,on=i===s.backupIndex,m=options[mid];
     line(y,on,'backupPick:'+i);
     if(mid===(cur.backup??-1))put(6,y,'✓',mint,1);
     put(9,y,m?m.name:'Off',on?sky:fg,on);
     if(m){
      const acct=accounts[m.p],issue=fallbackProblem(s,cur,mid);
      put(27,y,acct[0]+' · '+acct[1],dim);
      end(y,issue||acct[2],issue||m.p===1?amber:purple)
     }else put(27,y,'Wait for reset, then resume',dim)
    });
    const why=chosen?fallbackProblem(s,cur,id):'';
    put(5,14,why||'If the fallback cannot continue, wait for the original account.',why?amber:dim);
    hint('↑↓ Choose',why?'':chosen?'Enter Review':'Enter Apply','Enter','Esc Limits')
   }else{
    page('F6  Enable fallback?',role,amber);
    const acct=accounts[chosen.p];
    put(5,7,'Primary',dim);put(21,7,primary.name,fg,1);
    put(5,8,'Fallback',dim);put(21,8,chosen.name,sky,1);end(8,acct[0]+' · '+acct[1],purple);
    put(5,10,'On a limit, send this session’s active context and tool results',fg);
    put(5,11,'to '+acct[0]+' so '+chosen.name+' can continue the turn.',fg);
    put(5,13,chosen.p===1?'API charges may apply to the selected work account.':'Uses the selected account’s subscription allowance.',amber);
    put(5,14,'This session only. Your unsent draft stays here.',dim);
    put(5,16,'Enter Enable',mint,1,null,'Enter');end(16,'Esc Cancel',dim,'Escape')
   }
  }else if(s.sub==='tools'&&calls.length){

   const sorted=ranked(s);
   const full=s.tab===1,start=Math.max(0,Math.min(s.toolIndex-3,sorted.length-7));
   const count=sorted.length>7?(start+1)+'–'+(start+7)+' of '+sorted.length:sorted.length+(sorted.length===1?' call':' calls');
   page('F6  Tool results',(full?'Session':'Active context')+' · '+count);
   toolNames.forEach((title,i)=>{
    const total=toolSum(calls,i),on=s.toolType===i;
    put([5,19,35,51][i],6,' '+title+' '+fmt(total)+' ',on?night:total?types[i]:muted,1,on?mint:night,'filterTools:'+i)
   });
   put(6,7,'Tool',dim);put(17,7,'Call',dim);end(7,'Tokens ↓',dim);
   if(full)put(45,7,'State',dim);
   sorted.slice(start,start+7).forEach((r,i)=>{
    const y=8+i,on=i+start===s.toolIndex,id='pickTool:'+(i+start);
    line(y,on,id);
    put(6,y,toolNames[r.type],types[r.type],on);
    put(17,y,clip(r.label,full?27:34),fg,on);
    if(full){
     const state=retention(cur,r);
     put(45,y,state,state==='Active'?mint:dim,on)
    }
    const size=full?7:10,n=Math.max(1,Math.round(size*r.count/calls[0].count));
    put(63-size,y,'█'.repeat(n),types[r.type]);put(63-size+n,y,'░'.repeat(size-n),rule);
    right(y,fmt(r.count),on?sky:fg,on,null,id,71)
   });
   put(5,16,'←→ Filter',sky);put(18,16,'↑↓ Select',dim);put(31,16,'Enter Result',mint,1,null,'Enter');end(16,full?'Esc Session':'Esc Context',dim,'Escape')
  }else if(s.sub==='result'&&calls.length){
   const item=inspected(s),rows=wrappedCall(item),top=s.toolTop;
   const cut=item.removed||(!item.kept&&cur.firstTrim);
   const state=retention(cur,item),mark=state==='Compacted'?'Compaction #'+cut:state==='Active'?'In context':state;
   page('F6  Tool result',mark+' · '+fmt(item.count)+' tokens');
   put(5,6,toolNames[item.type],types[item.type],1);
   put(16,6,clip(item.label,54),fg,1);
   put(5,7,'─'.repeat(66),rule);
   const last=Math.min(rows.length,top+7)-1;
   right(7,' Lines '+(rows[top].idx+1)+'–'+(rows[last].idx+1)+' / '+item.lines.length+' ',dim,0,night,'',71);
   rows.slice(top,top+7).forEach(({idx,col,text},i)=>{
    const y=8+i,x=col?13:11;
    if(col)put(9,y,'↪',muted);
    else right(y,String(idx+1),muted,0,null,'',9);
    a[y].source={idx,x,text};
    put(x,y,text,item.type===2&&text.startsWith('+')?mint:item.type===1&&!idx?sky:fg)
   });
   put(5,16,'↑↓ Scroll',dim);put(17,16,'← Prev',s.toolIndex?sky:muted,0,null,'ArrowLeft');
   put(25,16,'Next →',s.toolIndex+1<ranked(s).length?sky:muted,0,null,'ArrowRight');
   put(35,16,'Y Copy result',mint,1,null,'copyOutput');end(16,'Esc Tools',dim,'Escape')
  }else if(s.sub==='events'&&events.length){
   page('F6  Compaction history',role);
   put(5,6,'Time',dim);put(25,6,'Trigger',dim);right(6,'Before',dim,0,null,'',47);right(6,'After',dim,0,null,'',58);end(6,'Freed',dim);
   const first=Math.max(0,s.event-4);
   events.slice(first,first+5).forEach((entry,i)=>{
    const y=7+i,on=first+i===s.event,id='event:'+(first+i);
    line(y,on,id);put(6,y,checkpointStamp(entry),on?sky:fg,on);
    put(25,y,entry.trigger,entry.trigger==='Auto'?mint:purple);
    right(y,num(entry.before),fg,0,null,'',47);right(y,num(entry.after),sky,0,null,'',58);end(y,num(entry.before-entry.after),mint)
   });
   const entry=summaryAt(s);
   put(5,12,'─'.repeat(66),rule);
   put(6,12,' Summary #'+entry.id+' · '+entry.request.model+' ',purple,1,night);
   end(12,' '+(s.event+1)+' / '+events.length,dim);
   const excerpt=entry.request.summary.replace(/\s+/g,' ');
   const cut=excerpt.length>66?Math.max(1,excerpt.lastIndexOf(' ',65)):excerpt.length;
   put(5,13,excerpt.slice(0,cut),fg);put(5,14,clip(excerpt.slice(cut).trim(),66),dim);
   hint('↑↓ Select','Enter Summary','Enter','Esc Context');
   if(entry.source)put(38,16,'F3 Original',purple,1,null,'F3')
  }else if(s.sub==='summary'&&events.length){
   const entry=summaryAt(s),rows=narrowSummary(entry);
   page('F6  Summary #'+entry.id,checkpointStamp(entry));
   put(5,6,entry.request.model,sky,1);put(22,6,entry.trigger,entry.trigger==='Auto'?mint:purple);
   end(6,num(entry.before)+' → '+num(entry.after)+' tokens',dim);
   put(5,7,'─'.repeat(66),rule);put(6,7,' Summary sent to model ',purple,1,night);
   if(rows.length>7)end(7,' '+(s.summaryTop+1)+'–'+Math.min(s.summaryTop+7,rows.length)+' / '+rows.length,dim);
   rows.slice(s.summaryTop,s.summaryTop+7).forEach(({text,idx},i)=>{
    a[8+i].source={idx,x:5,text};put(5,8+i,text,fg)
   });
   put(5,16,'← Older',s.event+1<events.length?sky:muted,0,null,'ArrowLeft');
   put(14,16,'Newer →',s.event?sky:muted,0,null,'ArrowRight');
   if(entry.source)put(24,16,'F3 Original',purple,1,null,'F3');
   if(rows.length>7)put(37,16,'↑↓',dim);
   put(41,16,'Y Copy summary',mint,1,null,'copyOutput');end(16,'Esc History',dim,'Escape')
  }else if(s.sub==='policy'){
   page('F6  Autocompact',role);
   put(5,7,'When the next step might exceed available context',fg,1);
   const desc=['Compact between steps when needed.','Pause before summarizing older work.','Wait for me to compact or switch.'];
   policies.forEach((name,i)=>{const y=9+i,on=i===s.option;line(y,on,'pickPolicy:'+i);put(7,y,name,on?sky:fg,1);put(22,y,desc[i],fg);if(i===policyFor(cur))end(y,'✓',mint)});
   put(5,13,'Keeps decisions, open tasks and recent messages.',mint);
   put(5,14,'Auto is the default. Changes apply to this session only.',dim);
   hint('↑ ↓ Choose','Enter Apply')
  }else if(s.sub==='confirm'){
   page('F6  Compact context?',role,amber);
   put(5,7,'Summarize older messages and tool results?',fg,1);
   put(5,9,'Keep',mint,1);put(18,9,'Decisions, open tasks and recent turns',fg);
   put(5,10,'Keep',mint,1);put(18,10,'Draft and full transcript in history',fg);
   put(5,12,'Before',dim);put(18,12,num(cur.pct)+' tokens',fg);
   put(5,13,'Estimate',dim);put(18,13,'~32,000 tokens',sky);
   put(5,14,'Other sessions are unaffected.',dim);
   put(5,16,'Enter Compact',amber,1,null,'Enter');end(16,'Esc Cancel',dim,'Escape')
  }else{
   page('F6  Usage',s.tab===2?'Connected accounts':role);if(cur.life?.seen)end(6,'M Calls · '+cur.life.seen,sky,'m');
   const tabs=['Session','Context','Limits'],order=[1,0,2],actions=['usageTab','contextTab','limitsTab'];
   for(let i=0;i<3;i++){
    const on=s.tab===order[i];
    put(5+12*i,6,' '+tabs[i]+' ',on?base:dim,1,on?mint:night,actions[i])
   }
   const used=cur.pct||0,free=Math.max(0,live.cap-used);
   const meter=(x,y,width,parts,den)=>{
    let n=0,total=0;
    for(const [v,color] of parts){
     total+=v;
     const next=den?Math.min(width,Math.round(width*total/den)):0;
     put(x+n,y,'█'.repeat(next-n),color);n=next
    }
    put(x+n,y,'░'.repeat(width-n),rule)
   };
   put(5,16,'←→ View',dim);
   if(s.tab===0){
    const ledger=cur.cx?cxRows(s):null;
    const sum=fn=>ledger.filter(fn).reduce((n,a)=>n+a.n,0)/1000;
    const mcp=ledger?sum(a=>a.group==='MCP'):Math.min(used,extUsage(cur).total/1000);
    const local=ledger?sum(a=>['Files','Tools'].includes(a.group)):Math.min(used-mcp,calls.length?toolSum(calls)/1000:Math.floor((used-mcp)*(cur.compacted ? .17 : .6)));
    const tools=local+mcp,chat=Math.max(0,used-tools);
    const files=ledger?sum(a=>a.group==='Files'):calls.length?toolSum(calls,1)/1000:Math.round(local*.56),search=ledger?sum(a=>a.group==='Tools'&&/zexplore|refs |callers /.test(a.label)):calls.length?toolSum(calls,3)/1000:Math.round(local*.09),shell=Math.max(0,local-files-search);
    end(6,live.name,dim);
    put(5,8,'Active context',fg,1);put(24,8,num(used)+' / '+num(live.cap),fg);
    end(8,percent+'% full',percent>85?amber:mint);
    meter(5,9,66,[[chat,sky],[tools,purple]],live.cap);
    put(5,10,'■ '+(cur.cx?'Other ':'Messages ')+num(chat),sky);put(29,10,'■ Tools '+num(tools),purple);end(10,num(free)+' free',dim);
    put(5,11,'G Guidance · ~'+fileNumber(Object.values(kbPlan(s).used).reduce((a,b)=>a+b,0))+' tokens',sky,1,null,'g');
    if(mcp)end(11,'X MCP · ~'+num(mcp)+' tokens',sky,'x');
    if(local){
     if(calls.length)band(12,4,68,night,'tools');
     put(5,12,calls.length?'T Tool results ›':'Tool results',calls.length?sky:fg,1,null,calls.length?'tools':'');
     end(12,'Files '+num(files)+'   Shell '+num(shell)+'   zexplore '+num(search),purple)
    }else if(!mcp)put(5,12,'No tool results in context.',dim);
    if(events.length){
     const last=events[0];
     if(percent>85)put(5,13,'Low on space for the next step.',amber,1);
     else put(5,13,'✓ Compacted '+num(last.before)+' → '+num(last.after),mint,1,null,'historyCompactions');
     end(13,'H History ('+events.length+') ›',sky,'historyCompactions')
    }
    else if(percent>85)put(5,13,'Low on space for the next step.',amber,1);
    else if(cur.fresh&&used===0)put(5,13,'✓ Fresh task · Earlier turns remain in F3 History.',mint);
    put(5,15,'R Routing usage',purple,1,null,'r');put(5,14,'Autocompact',fg,1,null,'a');end(14,policies[policyFor(cur)]+' ▾',mint,'a');
    put(15,16,'A Auto',mint,1,null,'a');put(23,16,'Enter Detail',sky,1,null,'Enter');
    put(48,16,'G Info',sky,1,null,'g');put(55,16,'X MCP',sky,1,null,'x');
    if(used>1)put(36,16,'C Compact',sky,1,null,'c')
   }else if(s.tab===1){
    const total=cur.job?Math.max(1,Math.round(cur.pct*.9)):[680,1060,810,180,365,510,270][cur.id],cached=cur.job?Math.floor(total*.66):[470,920,670,121,260,403,201][cur.id],output=cur.job?Math.max(.1,Math.round(cur.pct*.1*10)/10):[9.1,12,11,2.2,5.3,7,4.1][cur.id];
    end(6,live.name,dim);
    put(5,8,'Input tokens',fg,1);put(20,8,total?num(total):'—',fg,1);
    put(43,8,'Output tokens',fg,1);end(8,total?num(output):'—',fg);
    if(total){
     meter(5,9,66,[[cached,mint],[total-cached,sky]],total);
     put(5,10,'■ Cached '+num(cached),mint);put(27,10,'■ Uncached '+num(total-cached),sky);end(10,Math.round(cached/total*100)+'% cached',dim)
    }else put(5,10,'Token counts unavailable for this session.',dim);
    if(lab(s)){
     put(5,11,'Subagents included',fg);end(11,cur.job?'600 in · 120 out':'20,550 in · 2,730 out',purple);
     band(12,4,68,night,'tools');
     put(5,12,'T Tool results ›',sky,1,null,'tools');
     end(12,calls.length+' calls · '+fmt(toolSum(calls))+' tokens',fg,'tools')
    }
    if(cur.cx?.cost){put(5,15,'Compaction · simulated',dim);end(15,'$'+cur.cx.cost.toFixed(2),purple)}
    put(5,13,'Active context',fg,0,null,'contextTab');end(13,num(used)+' / '+num(live.cap)+'  ·  '+percent+'% full',sky,'contextTab');
    put(5,14,live.p===1?'Estimated API cost':'Estimated API equivalent',fg);end(14,'$'+cur.cost,mint);
    put(17,16,'Enter Context',mint,1,null,'Enter');
    put(48,16,'G Info',sky,1,null,'g');put(55,16,'X MCP',sky,1,null,'x');
    if(lab(s))put(35,16,'F4 Subagents',purple,1,null,'F4')
   }else{
    const {rows,top,max}=allowances(s);
    const active=live.p;
    end(6,live.name+(stopped(s)?' · Limit reached':''),stopped(s)?red:warnColor(accountLevel(s,live.p),sky));
    put(7,7,'Account',dim);put(30,7,'Window',dim);put(43,7,'Remaining',dim);end(7,'Resets in',dim);
    rows.slice(top,top+7).forEach((item,i)=>{
     if(!item)return;
     const {p,label,remaining,reset,first}=item,y=8+i,on=p===active;
     if(on)band(y,4,68,sea);
     if(first||!i){
      if(on)put(5,y,'›',sky,1);
      put(7,y,accounts[p][0]+' · '+accounts[p][1],on?sky:fg,on)
     }
     put(30,y,label,fg);
     if(remaining===null){
      put(43,y,label==='API billing'?'—':'Unavailable',dim)
     }else{
      const color=warnColor(warnLevel(remaining),mint);
      const units=remaining===0?0:Math.max(1,Math.min(96,Math.round(remaining*.96)));
      const n=Math.floor(units/8),part=units%8;
      const filled='█'.repeat(n)+(part?'▏▎▍▌▋▊▉'[part-1]:'');
      put(43,y,filled,color);put(43+filled.length,y,'░'.repeat(12-filled.length),rule);
      right(y,remaining+'%',color,1,null,'',60)
     }
     end(y,reset||'—',reset?fg:dim)
    });
    if(max){
     put(16,16,'↑↓ Scroll',sky);
     put(28,16,(top+1)+'–'+(top+7)+' / '+rows.length,dim);
     put(40,16,'B Fallback',purple,1,null,'fallbackDemo');put(52,16,'F7 Model',mint,1,null,'F7')
    }else{
     put(16,16,'B Fallback · '+(options[cur.backup]?.name||'Off'),purple,1,null,'fallbackDemo');
     put(45,16,'F7 Model',mint,1,null,'F7')
    }
   }
   end(16,'Esc Back',dim,'Escape')
  }
 }else if(active==='workers'){
  const rows=workers(s),sel=rows[s.worker];
  const glyph=w=>w.halted?'■':w.done?'✓':mono?'›':spinner[(s.t+w.i*4)%10];
  const tone=w=>w.halted?amber:w.done?mint:sky;
  if(!rows.length){
   frame('F4  Subagents','This session');
   put(5,9,'No subagents in this session.',fg,1);
   put(5,11,'When zrig delegates a task, you can follow it here.',dim);
   end(16,'Esc Back',dim,'Escape')
  }else if(s.detail){
   const w=sel;
   frame(s.detail===2?'F4  Activity':'F4  Subagent','Turn '+w.turn+' · '+w.role+' · '+w.model);
   put(5,7,glyph(w),tone(w),1);put(8,7,w.name,fg,1);end(7,w.status+' · '+w.elapsed,tone(w));
   if(s.detail===1){
    put(5,9,w.goal,dim);
    put(5,13,'▣ '+cageLevels[cageStatus(cur)]+' · Parent restrictions · No inherited grants',cageStatus(cur)?amber:dim);
    end(13,'M MCP',sky,'m');end(15,'G Guidance',sky,'g');put(5,15,'B Context · '+cxPref(cur,'worker')+'k window',mint,1,null,'b');
    put(5,11,w.halted?'Partial':w.done?'Result':'Now',tone(w),1);put(14,11,w.text,fg);
    put(14,12,w.path,purple);
    put(5,14,'Tokens',dim);put(14,14,w.input.toLocaleString('en-US')+' in  ·  '+w.out.toLocaleString('en-US')+' out',fg);
    end(14,'Included in F6',dim,'F6');
    if(s.targetStop!==null){
     band(14,4,68,wine);band(15,4,68,wine);band(16,4,68,wine);
     put(5,14,'Stop “'+w.name+'”?',amber,1);
     put(5,15,'The parent gets a partial result. Existing edits stay.',fg);
     put(5,16,'Enter Stop',amber,1,null,'Enter');end(16,'Esc Keep running',fg,'Escape')
    }else{
     hint('↑ ↓ Select','Enter Activity');
     if(w.status==='Running')put(40,16,'S Stop',amber,1,null,'s');
     if(w.halted)put(40,16,'Parent notified',amber)
    }
   }else{
    w.log.forEach((t,i)=>{band(i+9,4,68,navy);put(6,i+9,t,i?fg:purple)});
    put(5,13,w.text,tone(w));put(5,14,w.path,dim);hint('↑ ↓ Select')
   }
  }else{
   const {front,past}=sections(s);
   frame('F4  Subagents',front.length?summary(front):'No active subagents');
   const drawRow=(w,y,old=false)=>{
     const on=w.i===s.worker,id='worker:'+w.i;
     line(y,on,id);band(y+1,4,68,on?cursorBG:night,id);
     put(6,y,glyph(w),tone(w),1);put(9,y,w.name,on?sky:old?dim:fg,1);
     put(34,y,w.model,purple);put(52,y,w.status,tone(w));end(y,w.elapsed,dim,id);
     put(9,y+1,clip(w.text,old?53:62),w.halted?amber:on?fg:dim);
     if(old)end(y+1,'Turn '+w.turn,dim,id)
   };
   let y=7;
   if(!front.length&&!s.older){put(5,8,'No new subagents this turn.',dim);y=9}
   for(const w of front){drawRow(w,y);y+=2}
   if(past.length){
    if(!s.older)y++;
    const on=s.worker===-1,id='historyRow';
    line(y,on,id);put(6,y,s.older?'▾':'›',sky,1);
    put(9,y,'Earlier turns',on?sky:fg,1);
    end(y,past.length+' subagent'+(past.length===1?'':'s'),on?sky:dim,id);
    y++;
    if(s.older)for(const w of past){drawRow(w,y,true);y+=2}
   }
   hint('↑ ↓ Select',s.worker===-1?(s.older?'Enter Collapse':'Enter Expand'):'Enter Inspect','Enter',s.older?'Esc Collapse':'Esc Back');
   if(past.length&&s.worker!==-1&&!s.older)put(38,16,'H History',sky,0,null,'historyRow')
  }
 }else if(active==='output'){
  const rows=commandRows(s),w=rows[s.agent],listView=s.output==='A';
  if(!w){
   frame('F5  Output','This session');put(5,9,'No command output in this session.',dim);end(16,'Esc Back',dim,'Escape')
  }else{
   const {rows:pieces,height,top,max,limit,offset}=displayRows(s,w.lines);
   const find=!listView&&s.logFind,matches=find&&logMatches(s,w.lines);
   const pos=top===max,signal=x=>x.live?sky:x.state==='Failed'?red:['Unknown','Stopped'].includes(x.state)?amber:mint;
   const glyph=x=>x.live?mono?'›':spinner[s.t%10]:x.state==='Failed'?'×':x.state==='Unknown'?'?':x.state==='Stopped'?'■':'✓';
   const state=w.live?pos?'Following':(max-top)+' below':w.exit;
   const len=w.lines.length,last=Math.min(top+height,pieces.length)-1;
   const range=len?(pieces[top].idx+1)+'–'+(pieces[last].idx+1)+' / '+len:'0 lines';
   if(listView){
    const first=Math.max(0,Math.min(rows.length-4,s.agent-1));
    frame('F5  Output',rows.some(r=>r.ext)?(first+1)+'–'+Math.min(first+4,rows.length)+' / '+rows.length+' results':rows.length+' commands');
    put(8,6,'Command',dim);put(42,6,'Source',dim);put(53,6,'Status',dim);end(6,'Time');
    rows.slice(first,first+4).forEach((r,j)=>{
     const i=first+j,y=7+j,on=s.agent===i,id='pickCmd:'+i;
     line(y,on,id);put(8,y,clip(r.cmd,32),on?sky:fg,on);put(42,y,r.owner,r.owner==='Main'?dim:purple);put(51,y,glyph(r),signal(r),1);put(53,y,r.state,signal(r));end(y,r.time,dim,id)
    });
    put(5,11,'─'.repeat(66),rule);
    put(6,11,' '+state+' ',w.live&&!pos?amber:signal(w),1,night,'End');end(11,' '+range+' ',dim);
    hint('↑ ↓ Command','Enter Expand');put(39,16,'Y Copy all',purple,1,null,'copyOutput');
   }else{
    band(0,0,W,navy);
    put(1,0,'F5 Output',mint,1,null,'Escape');
    put(12,0,'$',purple,1);put(14,0,clip(w.cmd,W-49),fg,1);
    const title=glyph(w)+' '+state;
    right(0,title,w.live&&!pos?amber:signal(w),1,null,'End',W-1);
    right(0,w.owner+' · '+w.time,dim,0,null,'',W-4-title.length);
    const y=H-2;
    band(y,0,W,night);
    if(find){
     const {hits,at}=matches,txt=find.text;
     band(y,0,W,navy);
     put(1,y,'/',mint,1,null,'findLog');
     const cap=W-45,shown=txt.length>cap?'…'+txt.slice(1-cap):txt;
     put(3,y,shown,fg,1);
     if(find.edit)put(3+shown.length,y,' ',night,0,mint);
     if(!txt)put(5,y,'Search this command',dim);
     if(txt)right(y,hits.length?(at+1)+' of '+hits.length:'No matches',hits.length?amber:red,1,null,'',W-31);
     if(find.edit)put(W-27,y,'Enter Jump',hits.length?sky:muted,1,null,'Enter');
     else {put(W-28,y,'n Next',sky,1,null,'n');put(W-20,y,'N Prev',sky,1,null,'N')}
     right(y,'Esc Clear',mint,1,null,'Escape',W-1)
    }else{
     put(1,y,'↑↓ Scroll',dim);put(11,y,'←→ Cmd',sky);
     put(19,y,s.wrap?'W Wrap on':'W Wrap off',s.wrap?mint:purple,1,null,'w');
     put(31,y,'/ Find',amber,1,null,'findLog');
     put(39,y,'Y Copy all',purple,1,null,'copyOutput');
     if(!s.wrap&&limit)put(50,y,'[ ]',sky);
     else if(!pos)put(50,y,'End',amber,1,null,'End');
     right(y,range,dim,0,null,'',W-12);right(y,'Esc List',mint,1,null,'Escape',W-1)
    }
   }
   for(let i=0;i<height;i++){
    const row=(listView?12:1)+i,line=pieces[top+i];
    if(!line){if(i===0)put(6,row,'No output. Command completed successfully.',dim);continue}
    const {idx,col,text,more}=line,t=w.lines[idx],x=listView?10:col?8:6;
    a[row].source={idx,x,text};
    if(!listView&&t.includes(' ... FAILED'))band(row,0,W,wine);
    if(col)put(5,row,'↪',muted);
    else put(listView?5:1,row,String(idx+1).padStart(3,' '),muted);
    if(offset>0&&t.length)put(4,row,'‹',sky,1,null,'[');
    if(more)put(listView?70:W-1,row,listView?'…':'›',sky,1,null,listView?'Enter':']');
    const color=/fail|error/.test(t)&&!t.includes('0 failed')?red:t.startsWith('test result')?mint:t.startsWith('Stopped')?amber:t.startsWith('  ')?purple:fg;
    if(text.endsWith(' ... ok')){put(x,row,text.slice(0,-2),fg);put(x+text.length-2,row,'ok',mint,1)}
    else if(text.endsWith(' ... FAILED')){put(x,row,text.slice(0,-6),fg);put(x+text.length-6,row,'FAILED',red,1)}
    else put(x,row,text,color);
    if(find)matches.hits.forEach((h,j)=>{
     if(h.idx!==idx)return;
     const start=col+offset,lo=Math.max(0,h.col-start),hi=Math.min(text.length,h.end-start);
     const on=j===matches.at;
     if(hi>lo)put(x+lo,row,text.slice(lo,hi),on?night:amber,1,on?amber:20)
    })
   }
  }
 }else if(active==='ask'||active==='approve'){
  const ask=active==='ask',edge=ask?purple:amber;
  frame(ask?'◆  Question':'◇  Approval request',ask?'Agent · Export':'zcage · Editor',edge);
  if(ask){
   put(5,7,'Where should CSV quoting be handled?',fg,1);
   [['Client','Keep the export service unchanged.'],['Host','Apply the fix for every client.'],['Other…','Write your own answer.']].forEach(([name,desc],i)=>{
    const y=9+i,on=i===s.pick;line(y,on,'answer:'+i,68,plum);put(6,y,String(i+1),purple,1);put(10,y,name,on?purple:fg,1);put(23,y,desc,dim)
   });
   if(s.pick===2){band(13,4,68,plum);put(5,13,'›',purple,1);put(7,13,s.reply||' Type an answer…',s.reply?fg:dim);put(7+s.reply.length,13,' ',base,0,purple)}
   else put(5,13,'Choose a number or type a custom reply.',dim);
   hint('↑ ↓ Choose','Enter Answer','Enter','Esc Draft',purple)
  }else{
   put(5,7,'Allow an edit to the CSV writer?',fg,1);
   band(9,4,68,wine);put(6,9,'src/report/csv.rs',amber,1);
   put(5,11,s.details?'- writer.write(field)?;':'Quote names containing commas before writing a row.',s.details?red:dim);
   if(s.details)put(5,12,'+ writer.write(&quote_csv(field))?;',mint);
   if(s.details)put(5,13,'Session access applies only to this file.',dim);
   [['Allow once',5],['Deny',23],['Allow for session',35]].slice(0,s.details?3:2).forEach(([t,x],i)=>{
    const on=s.pick===i;put(x,14,(on?'❯ ':'  ')+t,on?base:i===1?red:mint,1,on?(i===1?red:mint):night,'answer:'+i)
   });
   hint('← → Choose',s.pick<0?'Enter Confirm':s.pick===1?'Enter Deny':'Enter Allow','Enter','Esc Draft',s.pick<0?dim:amber);
   put(38,16,s.details?'Space Less':'Space Details',sky,0,null,'details')
  }
 }else if(active==='model'){
   const m=options[s.target],list=matches(s),scope=s.page==='scope',edit=s.page==='effort',overflow=s.page==='overflow',confirming=s.page==='confirming';
   const selected=scope||overflow||confirming?options[desired(s)]:m;
   const acct=accounts[selected.p],withHistory=cur.pct||0,large=tooLong(s,selected.id),blocked=locked(s,selected.id);
   const title=edit?'Reasoning effort':scope?'Apply model':overflow?'Context too large':confirming?'Confirm switch':'Model';
   const edge=edit?purple:overflow||confirming?amber:mint;
   const bg=night;
   frame('F7  '+title, 'Current  '+live.name+' · '+origin(s),edge);
   function line(y,sel,id,h=cursorBG){band(y,4,68,sel?h:bg,id);put(4,y,sel?'❯':' ',sel?sky:dim,1)}
   function end(y,t,col,b=0,id=''){right(y,t,col,b,null,id,71)}
   function details(){
    put(5,7,selected.name,sky,1);put(24,7,acct[0]+' · '+acct[1],dim);end(7,acct[2],selected.p===1?amber:purple,1)
   }
   function note(y,t,col=dim){put(5,y,clip(t,66),col)}
   let action='Review',bind='Enter',hint='↑ ↓ Choose',back='Esc Back';
   if(edit){
    details();
    const [def,levels]=profiles[m.id],chosen=pendingLevel(s,m.id);
    levels.forEach((level,i)=>{
     const y=i+9,on=i===s.level;
     line(y,on,'level:'+i,plum);
     put(6,y,level===chosen?'✓':' ',mint,1);put(9,y,level,on?purple:fg,1);
     put(20,y,({Low:'Quick edits',Medium:'Everyday work',High:'Complex changes',Max:'Deep analysis'})[level],dim);
     if(level===def)end(y,'Provider default',dim)
    });
    note(14,s.direct?'Remember this effort for '+m.name+' only.':'Saved for '+m.name+' when you apply the model.');
    action=s.direct?'Save':'Select';bind='applyEffort';if(s.direct)back='Esc Cancel'
   }else if(scope){
    details();note(8,'Effort');put(13,8,s.scope===3?effort(s,selected.id):pendingLevel(s,selected.id),purple,1);
    const rows=[['This session','Leave both defaults unchanged'],['This repository','Remember for '+cur.root],['Global default','Keep existing repository overrides']];
    if(repository(s).model!=null)rows.push(['Clear repo override','Use '+options[s.global].name+' here']);
    rows.forEach(([name,explain],i)=>{
     const y=10+i,sel=i===s.scope;
     line(y,sel,'scope:'+i);put(7,y,name,sel?sky:fg,sel);put(30,y,explain,dim)
    });
    if(blocked)note(14,'Usage limit reached · Check F6 Limits',amber);
    else if(large)note(14,withHistory+'k tokens exceed the '+selected.cap+'k window. Choose how to continue.',amber);
    else if(selected.p!==live.p)note(14,(cur.pending?'Resume and share this conversation with ':'The next turn shares conversation history with ')+acct[0]+'.',amber);
    else note(14,cur.pending?'Resume the paused turn with this model.':'The change takes effect on your next turn.');
    action=blocked?'':large?'Continue':cur.pending?'Resume':'Apply';bind='apply';
   }else if(overflow){
    note(7,selected.name+' can use '+selected.cap+'k tokens. This conversation has '+withHistory+'k.',fg);
    const rows=[['Compact conversation','Summarize earlier turns and keep recent messages.'],['Start fresh','Open an empty session. Keep this thread and its draft in F3.']];
    rows.forEach(([name,desc],i)=>{
     const y=9+i*3,sel=i===s.path;
     line(y,sel,'path:'+i);
     band(y+1,4,68,sel?cursorBG:bg,'path:'+i);
     put(7,y,name,sel?sky:fg,1);put(7,y+1,desc,dim);
    });
    note(15,'Nothing changes until you confirm.',dim)
   }else if(confirming){
    details();
    const fresh=s.path===1;
    put(5,9,fresh?'Start a fresh session?':'Compact this conversation?',fg,1);
    note(10,fresh?'Your original conversation and draft stay together in F3.':'The model gets a summary in place of older turns.');
    note(11,fresh?'The new session starts without history or a draft.':'Your transcript and unsent draft stay intact.');
    note(13,'Scope   '+(scopes[s.scope]||'Clear repo override'),purple);
    note(14,fresh?'No prior messages will be shared.':'The next turn shares the summary and recent turns with '+acct[0]+'.',fresh?dim:amber);
    hint='';action=fresh?'Start fresh and switch':'Compact and switch';bind='commit'
   }else{
    band(6,4,68,bg);put(5,6,'',sky,1);put(8,6,s.filter||' Type a model, provider or account…',s.filter?fg:dim);
    put(8+s.filter.length,6,' ',base,0,sky);end(6,(list.indexOf(m)+1)+' / '+list.length,dim);
    const first=Math.max(0,Math.min(list.indexOf(m)-3,list.length-6));list.slice(first,first+6).forEach((o,i)=>{
     const y=7+i,sel=o===m,owner=accounts[o.p],off=locked(s,o.id),over=tooLong(s,o.id);
     line(y,sel,'model:'+o.id);
     put(6,y,o===live?'✓':off?'◇':' ',off?amber:mint,1);
     put(9,y,o.name,sel?sky:off?dim:fg,sel);
     put(27,y,owner[0],dim);put(41,y,owner[1],dim);
     end(y,off?rtUnavailable(s,o.id):over?'◇ '+o.cap+'k':o.cap+'k',off||over?amber:dim,sel)
    });
    if(!list.length){note(9,'No matches. Esc clears the filter.');action=''}
    if(list.length){
     const n=Math.min(8,Math.round(withHistory*8/m.cap));
     band(13,4,68,navy);band(14,4,68,navy);
     put(5,13,'Context',dim);put(13,13,'█'.repeat(n),large?amber:mint);put(13+n,13,'░'.repeat(8-n),rule);
     put(22,13,withHistory+'k / '+m.cap+'k',large?amber:fg);
     put(37,13,'Effort',dim,0,null,'previewEffort');put(44,13,pendingLevel(s,m.id)+' ▾',purple,1,null,'previewEffort');
     end(13,acct[2],m.p===1?amber:purple,1);
     note(14,'Supports');put(14,14,profiles[m.id][2],fg);
     if(blocked){note(15,rtUnavailable(s,m.id)+' · Check connection or local models',amber);action=''}
     else if(large)note(15,'Over by '+(withHistory-m.cap)+'k · Compact or start fresh to switch.',amber);
     if(!s.filter){if(large||blocked){band(14,4,68,navy);put(5,14,clip(blocked?rtUnavailable(s,m.id):'Context too large · review before switching',62),amber,1)}band(15,4,68,night);put(5,15,'! Routing',sky,1,null,'!');put(17,15,'+ Providers',sky,1,null,'+');put(31,15,'= Local',sky,1,null,'=');put(42,15,'* One prompt',purple,1,null,'*')}
     if(!blocked)put(39,16,'Tab Effort',purple,1,null,'previewEffort')
    }
    back=s.filter?'Esc Clear':'Esc Cancel'
   }
   if(hint)put(5,16,hint,dim);
   if(action)put(hint?20:5,16,'Enter '+action,confirming?amber:edit?purple:edge,1,null,bind);
   end(16,back,dim,0,'Escape');
  }
 if(active==='workers'&&!s.detail&&!exRelated(s))put(5,6,'A Advisors · '+(cur.routing?.consults.length||0),purple,1,null,'a');
 if(active==='chat'&&!s.waiting&&!s.recall&&!s.confirm&&!cur.pending&&!s.notice&&!home(s)&&!cur.files?.length&&!cur.queue.length){
  const a=cur.routing?.consults[0];
  if(a&&a.plan.task===(cur.cx?.id||1)){band(17,2,72,base,'rtConsults');put(3,17,'◈ '+a.role+' · '+rtModels[a.plan.pick.id]+' · '+(a.cancelled?'Cancelled':a.ticks?'Consulting…':'Complete')+' · F4 A',purple,1,null,'rtConsults')}
  else if(cur.job?.routed)put(3,17,'◇ '+cur.job.routed+' · F6 R',sky,1,null,'F6')
 }
 if(active==='chat'&&home(s)&&s.provider&&s.onboard?.accounts[s.onboard.active]&&s.focus<0&&!cur.turns.length&&!s.list.some(x=>x.turns.length)){const account=s.onboard.accounts[s.onboard.active];band(18,28,46,base);right(18,account.label+' · '+account.billing,dim,0,null,'F7')}
 if(active==='chat'&&s.restricted){const y=home(s)?s.min?3:7:0;band(y,41,34,base);put(43,y,'Restricted · /trust',amber,1)}
 if(active==='chat'&&home(s)&&s.notice){band(18,2,72,base);put(2,18,clip(s.notice,70),mint)}
 const entry=recalled(s);
 if(s.recall&&!entry&&active==='chat'){
  band(18,2,72,base);put(2,18,'No matching inputs',amber,1);
  if(repository(s,cur).inputs.length)right(18,'Home then ↑ for all inputs',dim)
 }
 if(entry&&active==='chat'){
  const color=entry.command?purple:sky;
  band(18,2,72,base);
  put(2,18,'↑',color,1,null,'ArrowUp');put(4,18,'↓',color,1,null,'ArrowDown');
  const {prefix,index,items}=s.recall;
  put(6,18,prefix||s.recall.query?'Matches':'Input history',fg,1);put(21,18,(index+1)+' / '+items.length,dim);
  const kind=entry.command?'Command':'Prompt';
  put(32,18,kind,color,1);put(32+kind.length,18,' · '+clip(cur.root.split('/').at(-1),6),dim);
  put(49,18,'→ Edit',sky,1,null,'ArrowRight');right(18,'Esc Draft',dim,0,null,'Escape');
  band(20,3,70,mono?base:entry.command?plum:sea);
  put(4,20,'❯',color,1);put(6,20,clip(entry.text,50),entry.command?purple:fg,1,null,'ArrowRight');
  if(prefix)put(6,20,entry.text.slice(0,Math.min(prefix.length,49)),mint,1,null,'ArrowRight');
  if(s.recall.words)markWords(6,20,entry.text,s.recall.words,0,entry.text.length>50?49:50,false,true);
  const verb=entry.command?'Run':run(cur)?'Queue':'Send';
  if(!entry.command&&(stopped(s)||cur.pending))put(59,20,'Paused',amber);
  else button(58,20,verb+' Enter','Enter',true,color)
 }
 if(s.storageWarning&&repository(s,cur).unavailable&&active==='chat'&&!s.recall&&!s.waiting&&!cur.pending&&!stopped(s)&&!s.notice&&!currentAlert(s)){
  band(18,2,72,base);put(2,18,s.storageWarning,amber)
 }
 if(active==='chat'&&!s.recall&&s.focus<0&&s.provider)drawComposer();
 if(!fullscreen){
  const health=cageStatus(cur);
  if(['chat','permission','ask','approve'].includes(active))put(32,21,'▣',[mint,amber,red][health],1,null,'permission');
  if(health){
   const msg=health===2?'zcage unavailable · Execution paused':'Reduced · Command isolation offline · Read only';
   const y=['skyline','asciiSky'].includes(a[0][2][4])?8:active==='files'&&s.picker.mode==='preview'?0:1;band(y,2,72,wine,'permission');
   put(3,y,'! '+msg,health===2?red:amber,1);right(y,'Ctrl+K Z Cycle',amber,0,null,'cycleCage',72);
   if(active==='chat'&&!s.recall&&s.focus<0&&cagePaused(cur)){
    const status=19-Math.min(5,draftLayout(cur,50).rows.length);
    band(status,2,72,navy);put(3,status,'Paused',amber,1);right(status,'Ctrl+O Sandbox',sky,0,null,'permission');
    if(!s.waiting){band(20,58,14,navy,'permission');put(59,20,'Paused',amber,1)}
   }
  }
 }
 if(active==='chat'&&!s.recall&&!s.waiting&&!s.confirm&&s.provider&&s.gate==='open'){
  const issue=extIssue(cur),pending=cur.ext?.pending;
  if(issue){
   const y=home(s)&&!s.min&&s.scene==='horizon'?8:1,id=pending?'extDemo:pending':'extDemo:mcp';
   band(y,2,72,pending?wine:navy,id);put(3,y,clip('◇ '+issue,52),amber,1);right(y,pending?'Tab Review':'/mcp',sky,1,null,id,72)
  }else if(cur.kbSuggestion||cur.kbWarning){
   const y=home(s)&&!s.min&&s.scene==='horizon'?8:1;
   band(y,2,72,navy);put(3,y,clip(cur.kbSuggestion?'◇ Remember this preference?':cur.kbWarning,53),amber,1);
   right(y,cur.kbSuggestion?'Tab Review':'F6 G',sky,1,null,cur.kbSuggestion?'Tab':'F6',72)
  }else if(cur.job?.state==='done'&&!cur.draft&&!s.notice&&!cageStatus(cur)){
   if(extAvailable(cur,extById.release)&&prefValue(cur,'plugins.release.hook')){
    band(1,2,72,navy);put(3,1,'Release notes · Draft from test results with /notes',purple)
   }else if(extEnabled(cur,extById.cargo)&&prefValue(cur,'plugins.cargo.indicator')&&cur.job.kind==='test'){
    band(1,2,72,navy);put(3,1,cur.job.fail?'Cargo · 1 failed':'Cargo · Tests passed',cur.job.fail?amber:mint)
   }
  }
 }
 if(active==='chat'&&s.onboard?.hint&&!s.notice&&!s.waiting&&!s.recall&&!current(s).kbWarning&&!current(s).kbSuggestion&&!cageStatus(cur)&&!extIssue(cur)){
  band(1,2,72,base);put(3,1,s.onboard.hint,sky)
 }
 if(active==='chat'&&s.config&&prefNotice(s)){
  const y=home(s)&&!s.min&&s.scene==='horizon'?8:1;
  band(y,2,72,wine,'configReload');put(3,y,clip(prefNotice(s),49),amber,1);
  right(y,'/config reload',sky,1,null,'configReload',72)
 }
 if(active==='chat'&&!home(s)&&cur.ex&&!s.waiting&&!s.recall&&!s.confirm&&!s.scroll)exBanner(s,cur,{put,band,right,clip});
 if(s.prefix){band(H-2,0,W,navy);put(2,H-2,'1–9,0 Fn  Q Appearance  A Agent  F Files  E Queue  H Run  P Paste',amber,1)}
 strip(H-1,s.prefix||s.loud,active);
 return a
}

// Source offsets always refer to the original text. Markers and soft breaks
// exist only in the visual layout. A paste is a single editable range.
const pasteLines=text=>text.split(/\r\n|\r|\n/).length;
const folding=text=>text.length>500||pasteLines(text)>5;
const pasteLabel=text=>'[Pasted '+(pasteLines(text)>1?pasteLines(text)+' lines':text.length+' chars')+']';
const estimated=text=>Math.ceil(text.length/4);
const flatText=text=>text.replace(/[\x00-\x1f\x7f-\x9f]/g,' ');
const sourceSnapshot=v=>({draft:v.draft,cursor:v.cursor,folds:v.folds||[]});
function setDraft(v,text,folds=[]){
 Object.assign(v,{draft:text,cursor:text.length,folds,undos:[],redos:[],goal:null,topLine:0})
}
function replaceRange(v,start,end,text,fold=false){
 if(start===end&&!text)return;
 const folds=[];
 for(const r of v.folds||[]){
  if(r.end<=start)folds.push(r);
  else if(r.start>=end){
   const d=start+text.length-end;
   folds.push({start:r.start+d,end:r.end+d})
  }
 }
 if(fold&&text.length)folds.push({start,end:start+text.length});
 (v.undos??=[]).push(sourceSnapshot(v));if(v.undos.length>100)v.undos.shift();
 v.redos=[];v.goal=null;
 v.folds=folds.sort((a,b)=>a.start-b.start);
 v.draft=v.draft.slice(0,start)+text+v.draft.slice(end);
 v.cursor=start+text.length
}
// The transcript only needs text, not per-character cursor offsets. Cache the
// current prompt so progress animation never reflows a large paste per tick.
const promptCache=new WeakMap();
function promptRows(turn,width){
 const previous=promptCache.get(turn);
 if(previous?.width===width&&previous.text===turn[0])return previous.rows;
 const rows=[];
 for(const raw of turn[0].split(/\r\n|\r|\n/)){
  const line=flatText(raw.replace(/\t/g,'    '));
  for(let start=0;start<line.length||!start;start+=width)rows.push({text:line.slice(start,start+width)})
 }
 promptCache.set(turn,{width,text:turn[0],rows});return rows
}
function draftLayout(v,width){
 if(v.readonly)return {rows:promptRows(v.source,width),line:0,x:0};
 const text=v.draft,rows=[],folds=v.folds||[];
 const segments=apSegment&&/[^\x00-\x7f]/.test(text)?apSegment.segment(text):null;
 let row,fi=0;
 function begin(pos){row={text:'',points:[{pos,x:0}],chips:[]};rows.push(row)}
 begin(0);
 for(let i=0;i<text.length;){
  const fold=folds[fi],chip=fold?.start===i;
  if(!chip&&(text[i]==='\n'||text[i]==='\r')){
   i+=text.startsWith('\r\n',i)?2:1;begin(i);continue
  }
  let glyph=chip?pasteLabel(text.slice(i,fold.end)):segments?.containing(i)?.segment??String.fromCodePoint(text.codePointAt(i));
  const next=chip?fold.end:i+glyph.length;
  if(glyph==='\t')glyph=' '.repeat(4-row.text.length%4);
  const unicode=segments&&!chip&&/[^\x00-\x7f]/.test(glyph);
  const cells=unicode?(/\p{Extended_Pictographic}|\p{Regional_Indicator}|[\u1100-\u115f\u2e80-\ua4cf\uac00-\ud7a3\uf900-\ufaff\uff01-\uff60]/u.test(glyph)?2:1):glyph.length;
  if(row.text.length+cells>width)begin(i);
  if(unicode){
   (row.clusters??=[]).push({x:row.text.length,cells,glyph:flatText(glyph)});
   glyph=' '.repeat(cells)
  }
  if(chip){row.chips.push({x:row.text.length,label:glyph,index:fi});fi++}
  row.text+=flatText(glyph);i=next;
  row.points.push({pos:i,x:row.text.length})
 }
 if(row.text.length===width)begin(text.length);
 let line=rows.length-1;
 while(line>0&&rows[line].points[0].pos>v.cursor)line--;
 const points=rows[line].points,point=points.find(p=>p.pos>=v.cursor)||points.at(-1);
 return {rows,line,x:point.x}
}
function vertical(v,width,delta){
 const {rows,line,x}=draftLayout(v,width);
 if(!rows[line+delta])return false;
 v.goal??=x;
 const points=rows[line+delta].points;
 let target=points.findLast(p=>p.x<=v.goal)||points[0];
 if(target.pos===rows[line+delta+1]?.points[0].pos&&points.length>1)target=points.at(-2);
 v.cursor=target.pos;return true
}
const apSegment=typeof Intl.Segmenter==='function'?new Intl.Segmenter(undefined,{granularity:'grapheme'}):null;
function adjacent(v,dir){
 const i=v.cursor,t=v.draft;
 const block=v.folds?.find(f=>dir<0?f.end===i:f.start===i);
 if(block)return dir<0?block.start:block.end;
 if(apSegment&&/[^\x00-\x7f]/.test(t)){
  const g=apSegment.segment(t).containing(dir<0?i-1:i);
  if(g)return dir<0?g.index:g.index+g.segment.length
 }
 if(dir<0)return Math.max(0,i-(t.slice(Math.max(0,i-2),i)==='\r\n'||/[\uDC00-\uDFFF]/.test(t[i-1])?2:1));
 return Math.min(t.length,i+(t.startsWith('\r\n',i)||t.codePointAt(i)>65535?2:1))
}
function editText(v,k,wide=false){
 const t=v.draft,i=v.cursor;
 const move=pos=>{v.cursor=pos;v.goal=null};
 const insert=text=>replaceRange(v,i,i,text);
 const kill=(a,b)=>{if(b>a){v.killed=t.slice(a,b);replaceRange(v,a,b,'')}};
 if(k.startsWith('paste:')){
  const text=k.slice(6);replaceRange(v,i,i,text,!wide&&prefValue(v,'composer.fold')&&folding(text));return true
 }
 if(k.startsWith('replace:')){
  const [start,end,text]=JSON.parse(k.slice(8));
  replaceRange(v,start,end,text,!wide&&prefValue(v,'composer.fold')&&folding(text));return true
 }
 if(k.startsWith('caret:')){move(Math.min(t.length,Math.max(0,+k.slice(6))));return true}
 if(k==='undoText'||k==='redoText'){
  const undo=k==='undoText',item=(undo?v.undos:v.redos)?.pop();
  if(item){(undo?v.redos:v.undos).push(sourceSnapshot(v));Object.assign(v,item);v.goal=null}
  return true
 }
 if(k==='newline'){insert('\n');return true}
 if(k==='ArrowLeft'||k==='ArrowRight'){move(adjacent(v,k==='ArrowLeft'?-1:1));return true}
 if(k==='Backspace'){replaceRange(v,adjacent(v,-1),i,'');return true}
 if(k==='Delete'){replaceRange(v,i,adjacent(v,1),'');return true}
 if(k==='yank'){insert(v.killed||'');return true}
 if(k==='docStart'||k==='docEnd'){move(k==='docStart'?0:t.length);return true}
 if(!['Home','End','wordLeft','wordRight','killLeft','killRight','killWord','killNextWord'].includes(k))return false;
 const left=k==='Home'||k==='wordLeft'||k==='killLeft'||k==='killWord',word=/word/i.test(k);
 let target;
 if(word){
  const len=(left?t.slice(0,i).match(/\S*\s*$/):t.slice(i).match(/^\s*\S*/))[0].length;
  target=i+(left?-len:len)
 }else if(left)target=i?t.lastIndexOf('\n',i-1)+1:0;
 else{target=t.indexOf('\n',i);if(target===-1)target=t.length;else if(t[target-1]==='\r')target--}
 for(const fold of v.folds||[])if(target>fold.start&&target<fold.end)target=left?fold.start:fold.end;
 if(k.startsWith('kill')){
  if(target===i)target=adjacent(v,left?-1:1);
  kill(Math.min(i,target),Math.max(i,target))
 }else move(target);
 return true
}
function editShortcut(key,ctrl,alt,shift){
 if(alt)return ({b:'wordLeft',f:'wordRight',d:'killNextWord',z:'redoText',left:'wordLeft',right:'wordRight',backspace:'killWord'})[key];
 if(ctrl)return ({a:'Home',e:'End',j:'newline',u:'killLeft',w:'killWord',y:'yank',d:'Delete',x:'editor',
  z:shift?'redoText':'undoText',left:'wordLeft',right:'wordRight',home:'docStart',end:'docEnd'})[key]
}
function editAction(s,k){
 const v=current(s),panel=s.editor;
 if(panel){
  if(k==='Escape'||k==='closeEditor'||k==='saveEditor'||k==='editor'||k==='Ctrl+Enter'){
   if(!panel.readonly&&k!=='Escape'&&k!=='closeEditor'){
    if(panel.fold){
     const {start,end}=panel.fold;
     replaceRange(v,start,end,panel.draft,folding(panel.draft))
    }else if(panel.draft!==v.draft){
     let a=0,b=v.draft.length,c=panel.draft.length;
     while(a<b&&a<c&&v.draft[a]===panel.draft[a])a++;
     while(a<b&&a<c&&v.draft[b-1]===panel.draft[c-1]){b--;c--}
     replaceRange(v,a,b,panel.draft.slice(a,c));v.cursor=panel.cursor
    }else v.cursor=panel.cursor
    const inside=v.folds?.find(f=>f.start<v.cursor&&v.cursor<f.end);
    if(inside)v.cursor=inside.end
   }
   s.editor=null;s.overlay='';s.prefix=false;return true
  }
  if(k==='reset'||k==='restart')return false;
  if(panel.readonly){
   const n=draftLayout(panel,64).rows.length;
   const step={ArrowDown:1,ArrowUp:-1,PageDown:16,PageUp:-16,Home:-n,End:n}[k];
   if(step)panel.topLine=Math.max(0,Math.min(Math.max(0,n-17),panel.topLine+step));
   return true
  }
  if(k==='prefix'){s.prefix=true;return true}
  if(s.prefix){s.prefix=false;if(k.toLowerCase()!=='k')return true;k='killRight'}
  if(k==='ArrowUp'||k==='ArrowDown'||k==='PageDown'||k==='PageUp'){
   for(let n=k.startsWith('Page')?16:1;n--;)
    if(!vertical(panel,64,k.endsWith('Up')?-1:1))break;
   return true
  }
  if(k==='Enter')k='newline';
  if(k==='Tab')k='paste:\t';
  if(!editText(panel,k,true)&&[...k].length===1)replaceRange(panel,panel.cursor,panel.cursor,k);
  return true
 }
 if(s.overlay||s.mode!=='chat'||s.confirm||s.gate!=='open'||s.prefix)return false;
 if(k==='viewPrompt'||k==='editor'||k==='editPaste'||k.startsWith('chip:')){
  const readonly=k==='viewPrompt';
  const fold=k.startsWith('chip:')?v.folds?.[+k.slice(5)]:k==='editPaste'?
    v.folds?.find(r=>v.cursor>=r.start&&v.cursor<=r.end)||v.folds?.at(-1):null;
  if(!fold&&(k==='editPaste'||k.startsWith('chip:')))return true;
  const text=readonly?v.turns.at(-1-(s.scroll||0))?.[0]:fold?v.draft.slice(fold.start,fold.end):v.draft;
  if(text==null)return true;
  s.editor={readonly,fold,draft:text,source:readonly?v.turns.at(-1-(s.scroll||0)):null,cursor:readonly||fold?0:v.cursor,topLine:0};
  s.overlay='editor';s.focus=-1;return true
 }
 if(s.focus>=0&&!k.startsWith('paste:')&&k!=='newline')return false;
 if(k==='ArrowUp'||k==='ArrowDown'){
  if(s.scroll||s.openRow>=0)return false;
  if(vertical(v,50,k==='ArrowUp'?-1:1))return true;
  return k==='ArrowDown'&&draftLayout(v,50).rows.length>1
 }
 if(k==='End'&&!v.draft&&!home(s))return false;
 if(k==='Backspace'&&!v.draft&&v.files?.length||k==='End'&&s.scroll)return false;
 if(editText(v,k)){
  s.focus=-1;s.openRow=-1;return true
 }
 return false
}

// Keep unsent text separate from submitted history. No transcript, run or
// provider state is loaded from a draft. Restore new sessions as draft shells.
function unsent(s,v){
 const editor=s.editor;
 if(editor&&!editor.readonly&&current(s)===v&&editor.draft!==(editor.fold?v.draft.slice(editor.fold.start,editor.fold.end):v.draft)){
  if(editor.fold){
   const temp=sourceSnapshot(v);
   replaceRange(temp,editor.fold.start,editor.fold.end,editor.draft,folding(editor.draft));
   return sourceSnapshot(temp)
  }
  return sourceSnapshot(editor)
 }
 return sourceSnapshot(v)
}
function draftKey(s){return 'zrig-drafts-v1-'+s.identity+(s.first?'-first':'')}
function restoreDrafts(s){
 s.draftIssue=false;s.scratch={};
 if(!s.store?.drafts)return;
 try{
  const raw=s.store.getItem(draftKey(s));
  if(!raw)return;
  const {items,active}=JSON.parse(raw);
  for(const item of Object.values(items)){
   const {id,root,draft,cursor,folds,files}=item;
   if(!Number.isSafeInteger(id)||id<0||![defaultRoot,'~/dev/zterm'].includes(root)||typeof draft!=='string'||
     !Number.isInteger(cursor)||cursor<0||cursor>draft.length||!Array.isArray(folds)||
     !folds.every((f,i)=>Number.isInteger(f.start)&&Number.isInteger(f.end)&&f.start>=(folds[i-1]?.end||0)&&f.end>f.start&&f.end<=draft.length))continue;
   let v=s.list.find(x=>x.id===id);
   if(!v&&(draft||files?.length)){
    v=newRecord(s,null);Object.assign(v,{id,root,ref:item.ref==='display'?'display':'main',title:'Recovered draft '+id})
   }
   if(!v||v.root!==root)continue;
   s.scratch[id]=item;
   setDraft(v,draft,folds);v.cursor=cursor;v.files=restoreFiles(s,v,files);
   if(id===active&&(draft||v.files.length))s.active=id
  }
 }catch{s.draftIssue=true}
}
function saveDraft(s,v){
 if(v?.mobileStaging)return;
 if(!s.store?.drafts||!v||!s.list.includes(v)||!prefValue(v,'sessions.drafts'))return;
 const {draft,cursor,folds}=unsent(s,v);
 const files=v.files||[],id=v.id;
 if(!draft&&!files.length&&id>=7)delete s.scratch[id];
 else s.scratch[id]={id,root:v.root,ref:v.ref,draft,cursor,folds,files:files.slice()};
 try{
  const data=JSON.stringify({items:s.scratch,active:s.active});
  s.store.setItem(draftKey(s),data);s.draftIssue=false
 }catch{s.draftIssue=true}
}
function draftEvent(s,key,k){
 const v=current(s),before=v.draft,caret=v.cursor,files=v.files,folds=v.folds,editor=s.editor,content=editor?.draft;
 key(k);
 if(before!==v.draft||caret!==v.cursor||files!==v.files||v.folds!==folds||content!==editor?.draft||editor&&!s.editor)saveDraft(s,v)
}

// Scripted zexplore and filesystem adapters share one in-memory checkout.
// Only an explicit browser drop or clipboard image supplies non-fixture data.
const fileName=path=>path.replace(/\/$/,'').split('/').at(-1);
const fileKind=path=>path.endsWith('/')?'dir':/\.(png|jpe?g|gif|webp)$/i.test(path)?'image':/\.pdf$/i.test(path)?'pdf':
 /\.(rs|md|txt|csv|json|toml|swift|py|html|js|ts|css|log|xml|yaml|yml|go|sh|c|h|cpp|java|sql|ini|diff|patch|jsx|tsx|rb)$/i.test(path)?'text':'binary';
const fileGlyph=f=>f.symbol?'':({dir:'',image:'',pdf:'',binary:''})[f.kind]||
 (f.path.endsWith('.rs')?'':f.path.endsWith('.csv')?'':f.path.endsWith('.md')?'':'');
const attachmentTokens=files=>(files||[]).reduce((n,f)=>n+f.tokens,0);
const fileLabels=files=>files.map(f=>f.label).join(', ');
const fileNumber=n=>n.toLocaleString('en-US');
const fileCost=n=>'~'+fileNumber(n);
const tokenCost=(kind,body,bytes=0)=>kind==='image'?768:kind==='pdf'?Math.max(1100,Math.ceil(bytes/12)):estimated(body);
const fileSupported=(s,f)=>f.kind==='text'||f.kind==='image'&&profiles[choice(s)][2].includes('Images')||
 f.kind==='pdf'&&profiles[choice(s)][2].includes('PDF');
const fileId=f=>f.origin+'|'+f.label;
const fileLabel=(path,range)=>path+(range?':'+range[0]+(range[0]===range[1]?'':'-'+range[1]):'');
const csvExample=[
 '// Delimited report output','use std::io::{self, Write};','','pub struct CsvWriter<W: Write> {',
 '    output: W,','    delimiter: u8,','}','','impl<W: Write> CsvWriter<W> {',
 '    pub fn write_record(&mut self, fields: &[String])','        -> io::Result<()> {',
 '        for (i, field) in fields.iter().enumerate() {','            if i > 0 {',
 '                self.output.write_all(&[self.delimiter])?;','            }',
 '            let escaped = quote_field(field);','            self.output.write_all(escaped.as_bytes())?;',
 '        }','        self.output.write_all(b"\\n")','    }','}','','fn quote_field(value: &str) -> String {',
 '    let quote = value.contains(\',\') || value.contains(\'"\');','    if quote {',
 '        let escaped = value.replace(\'"\', "\\\"\\\"");','        format!("\\\"{}\\\"", escaped)','    } else {',
 '        value.to_owned()','    }','}'];
const sampleCode=(title,n)=>Array.from({length:n},(_,i)=>
 ['#[test]', 'fn '+title+'_'+String(Math.floor(i/6)+1).padStart(2,'0')+'() {','    let report = fixture("quoted_name");',
 '    let output = render(&report);','    assert_eq!(output.rows().count(), 24);','}'][i%6]).join('\n');
const csvRows=(n,tag)=>Array.from({length:n},(_,i)=>i?[i,tag+' '+i,'north',24+i,'confirmed'].join(','):'id,name,region,amount,status').join('\n');
function makeWorkspace(root){
 const rows=[];
 function add(path,body='',git='',recent=0,ignored=false){
  const kind=fileKind(path);
  rows.push({path,body,git,recent,kind,ignored,origin:'repo',version:1,root})
 }
 if(root==='~/dev/zterm'){
  add('src/terminal/glyphs.rs',sampleCode('glyph_width',78),'M',8);
  add('tests/terminal.rs',sampleCode('terminal_resize',48),'A',7);
  add('assets/font-grid.png','Font grid · 960 × 540','?',6)
 }else{
  add('src/report/csv.rs',csvExample.join('\n')+'\n\n'+sampleCode('csv_round_trip',72),'M',12);
  add('tests/export.rs',sampleCode('export_quoted',108),'M',11);
  add('src/report/json.rs',sampleCode('json_export',66),'',10);
  add('tests/fixtures/customers.csv',csvRows(960,'Customer'),'A',9);
  add('src/report/writer.rs',sampleCode('write_report',84),'',8);
  add('docs/export.md','# Export formats\n\nCSV and JSON preserve column order.\n\n## CSV\nQuote fields with commas or double quotes.\n\n## JSON\nExport one object per row.','M',7);
  add('assets/report.png','Report preview · 1440 × 900','?',6);
  add('docs/schema.pdf','Report schema · PDF · 4 pages','',5);
  add('docs/CSV guide.md','# CSV guide\nUse UTF-8 and keep the header.','',4);
  add('tests/csv_export.rs',sampleCode('csv_export',72),'',3);
  add('tests/fixtures/empty.csv','id,name,region,amount,status');
  add('tests/fixtures/reports.csv',csvRows(120,'Report'));
  add('src/report/mod.rs','pub mod csv;\npub mod json;\npub mod writer;');
  add('src/main.rs',sampleCode('cli',114));
  add('zrig-client/src/client.rs',sampleCode('client',72));
  add('zrig-terminal/src/client.rs',sampleCode('terminal',54));
  add('tests/client_test.rs',sampleCode('client_test',96));
  add('assets/export.bin','Binary fixture');
  add('target/debug/export.log',sampleCode('generated',72),'!',0,true);
  add('target/reports/output.csv',csvRows(200,'Generated'),'!',0,true);
  add('src/report/csv_backup.rs',sampleCode('backup',12),'!',0,true)
 }
 add('README.md','# '+fileName(root)+'\n\nRun cargo test to check this checkout.','',2);
 add('Cargo.toml','[package]\nname = "'+fileName(root)+'"\nversion = "0.1.0"','',1);
 // Never include denied material in either source, even with ignored files shown.
 const dirs=new Map();
 for(const f of rows){
  let prefix='';
  for(const part of f.path.split('/').slice(0,-1)){
   prefix+=part+'/';
   dirs.set(prefix,(dirs.get(prefix)??true)&&f.ignored)
  }
 }
 for(const [dir,ignored] of dirs)add(dir,'',ignored?'!':'',0,ignored);
 return rows
}
const demoCheckouts=new Map([defaultRoot,'~/dev/zterm'].map(root=>[root,makeWorkspace(root)]));
const demoSymbols=[['CsvWriter',4,7],['write_record',10,20],['quote_field',23,31],['csv_round_trip_01',33,38]];
function workspace(s){
 const repo=repository(s),root=current(s).root;
 if(!repo.tree){
  repo.tree=demoCheckouts.get(root)||[];repo.index=new Map(repo.tree.map(f=>[f.path,f]));repo.recent=[];repo.versions={};
  try{
   const prefs=JSON.parse(s.store?.getItem('zrig-picker-v1-'+s.identity+'-'+encodeURIComponent(root))||'{}');
   repo.limit=Number.isSafeInteger(prefs.limit)&&prefs.limit>0?prefs.limit:4000;
   for(const [path,v] of Object.entries(prefs.versions||{}))if(repo.index.has(path)&&Number.isSafeInteger(v)&&v>1)repo.versions[path]=v;
   if(Array.isArray(prefs.recent))repo.recent=prefs.recent.filter(p=>typeof p==='string')
  }catch{repo.limit=4000}
 }
 return repo
}
function rememberFile(s,file){
 const r=workspace(s),root=current(s).root;
 if(file&&file.origin==='repo')r.recent=[file.path,...r.recent.filter(p=>p!==file.path)].slice(0,20);
 try{s.store?.setItem('zrig-picker-v1-'+s.identity+'-'+encodeURIComponent(root),JSON.stringify({recent:r.recent,limit:r.limit,versions:r.versions}))}
 catch{s.fileNote='Preference kept for this run'}
}
function currentSource(s,path){
 if(path.startsWith('mcp/'))return extResources(s).find(f=>f.path===path)||null;
 const repo=workspace(s),f=s.indexOff?repo.tree.find(f=>f.path===path):repo.index.get(path);
 if(!f)return null;
 const version=repo.versions[path]||1;
 if(version===1)return f;
 return {...f,version,git:'M',body:f.body.replace(/^.*$/m,'// Revised by another agent · revision '+version)}
}
function snapshot(f,range=f.range){
 const lines=range?f.body.split('\n'):null;
 if(range&&(f.kind!=='text'||range[0]<1||range[0]>range[1]||range[1]>lines.length))return null;
 const body=range?lines.slice(range[0]-1,range[1]).join('\n'):f.body;
 return {path:f.path,origin:f.origin,label:fileLabel(f.path,range),kind:f.kind,version:f.version,
  range,body,tokens:tokenCost(f.kind,body,f.bytes),bytes:f.bytes,root:f.root,symbol:f.symbol}
}
function restoreFiles(s,v,list){
 return (Array.isArray(list)?list:[]).flatMap(item=>{
  if(typeof item==='string'){
   const f=demoCheckouts.get(v.root)?.find(x=>x.path===item);
   return f?[snapshot(f)]:[]
  }
  if(!item||typeof item.body!=='string'||typeof item.path!=='string'||typeof item.label!=='string'||!Number.isFinite(item.tokens))return [];
  return [{...item,verify:item.origin==='drop'}]
 })
}
function fileIssue(s,item){
 if(!fileSupported(s,item))return 'Unsupported by '+options[choice(s)].name;
 if(item.origin==='drop')return item.verify?'Local snapshot needs review':'';
 const f=currentSource(s,item.path);
 if(!f||f.root!==item.root)return 'File unavailable';
 if(item.accepted===f.version)return '';
 const latest=snapshot(f,item.range);
 return !latest||latest.body!==item.body||latest.version!==item.version?'File changed':''
}
function fuzzyPath(value,query){
 const path=value.toLowerCase(),q=query.toLowerCase(),base=fileName(path);
 if(!q)return {score:0,marks:[]};
 if(q.length>path.length)return null;
 // Prefer whole components and the start of a basename over its extension.
 let score=-Infinity,marks=[];
 for(let start=path.indexOf(q[0]);start!==-1;start=path.indexOf(q[0],start+1)){
  let i=start,weight=0;const candidates=[];
  for(const ch of q){
   const next=path.indexOf(ch,i);
   if(next<0)break;
   weight+=(next===i?9:0)-(next-i);
   if(!next||path[next-1]==='/')weight+=22;
   else if('-_'.includes(path[next-1]))weight+=8;
   candidates.push(next);i=next+1
  }
  if(candidates.length!==q.length)continue;
  if(i-start===q.length)weight+=100;
  if(weight>score){score=weight;marks=candidates}
 }
 if(!marks.length)return null;
 score+=path===q?2000:base===q?1200:base.split('.')[0]===q?800:base.startsWith(q)?500:base.includes(q)?250:0;
 return {score:score-path.length/10,marks}
}
function fileMatches(s){
 const r=workspace(s),p=s.picker;
 const m=/:(\d+)(?:-(\d+))?$/.exec(s.fileTerm);
 const range=m?[Number(m[1]),Number(m[2]||m[1])]:null;
 const q=m?s.fileTerm.slice(0,m.index):s.fileTerm,symbols=q.startsWith('#');
 // The index provides precomputed file rows and definitions. The scan
 // fallback walks the demo paths and has no symbol information.
 const sources=symbols?s.indexOff?[]:demoSymbols.flatMap(([symbol,a,b])=>{
  const file=currentSource(s,'src/report/csv.rs');
  return file?[{...file,symbol,range:[a,b]}]:[]
 }):(s.indexOff?[...r.tree].sort((a,b)=>a.path.localeCompare(b.path)):r.tree);
 const rows=[];
 for(const raw of (symbols||!q?sources:sources.concat(extResources(s)))){
  if(raw.ignored&&!p.ignored)continue;
  const exclusion=prefValue(current(s),'tools.exclude');
  if(exclusion==='Ignored + fixtures'&&raw.path.startsWith('tests/fixtures/')||exclusion==='Ignored + tests'&&raw.path.startsWith('tests/'))continue;
  if(p.dir&&(!raw.path.startsWith(p.dir)||raw.path===p.dir))continue;
  if(!q&&p.browse&&raw.path.slice(p.dir.length).replace(/\/$/,'').includes('/'))continue;
  const f=symbols?raw:currentSource(s,raw.path),name=f.symbol||f.path;
  const match=fuzzyPath(name,symbols?q.slice(1):q);
  if(!match)continue;
  const recent=r.recent.indexOf(f.path),value=snapshot(f,range||f.range);
  const rank=recent>=0?100-recent:f.recent;
  rows.push({...f,...match,range:range||f.range,value,score:match.score+(!q&&!p.browse?rank*100:rank/1000)})
 }
 return rows.sort((a,b)=>b.score-a.score||Number(a.kind!=='dir')-Number(b.kind!=='dir')||a.path.localeCompare(b.path))
}
function openFiles(s,mode='list'){
 s.overlay='files';s.fileTerm='';s.fileIndex=0;s.focus=-1;s.fileNote='';
 s.picker={mode,dir:'',ignored:false,browse:false,pick:0};workspace(s)
}
function focusFiles(s,index=0){
 s.fileIndex=Math.max(0,Math.min(index,fileMatches(s).length-1))
}
function insertReference(s,item){
 const v=current(s),lead=v.cursor&&!/\s/.test(v.draft[v.cursor-1])?' ':'';
 const ref=/[\s"]/.test(item.label)?JSON.stringify(item.label):item.label;
 replaceRange(v,v.cursor,v.cursor,lead+'@'+ref+' ');rememberFile(s,item);s.overlay='';if(s.picker.importing)nextImport(s)
}
function previewFile(s,f,mark=false){
 const p=s.picker;
 p.mode='preview';p.source=f;p.lines=f.body.split('\n').map(t=>t.replace(/\r$/,''));
 p.cursor=(f.range?.[1]||1)-1;
 p.anchor=f.range?f.range[0]-1:mark?p.cursor:null;
 p.offset=0;p.top=Math.max(0,p.cursor-8);s.fileNote=''
}
function attachFile(s,f,range=f.range,approved=false){
 const p=s.picker,v=current(s),item=snapshot(f,range);
 if(!item){s.fileNote='Invalid line range';return}
 if(item.kind==='dir'){s.fileNote='Enter references a directory';return}
 if(!fileSupported(s,item)){s.fileNote='Reference only · '+options[choice(s)].name;return}
 const idx=(v.files||[]).findIndex(a=>fileId(a)===fileId(item));
 if(idx>=0&&v.files[idx].body===item.body&&v.files[idx].version===item.version&&!v.files[idx].verify){
  s.fileNote='Already attached';if(p.importing)nextImport(s);return
 }
 if(!approved&&item.tokens>workspace(s).limit){
  p.pending={f,range,item,back:p.mode};p.mode='warning';p.pick=0;return
 }
 const files=[...(v.files||[])];
 if(idx<0)files.push(item);else files[idx]=item;
 v.files=files;rememberFile(s,item);s.fileNote=(idx<0?'Attached ':'Updated ')+files.length+' · '+fileCost(attachmentTokens(files))+' tokens';
 if(p.importing){nextImport(s);return}
 p.mode='list'
}
function nextImport(s){
 const p=s.picker,f=p.importing.shift();p.pending=null;
 if(!f){s.overlay='';s.notice='Draft · '+(current(s).files?.length||0)+' attached';return}
 s.overlay='files';p.mode='import';p.source=f;
 if(!fileSupported(s,f)){s.fileNote='Reference only';return}
 const old=current(s).files?.find(a=>a.origin==='drop'&&a.path===f.path&&!a.range);
 if(old&&old.body!==f.body){p.mode='redrop';p.pick=0;return}
 if(old&&old.body===f.body&&!old.verify){nextImport(s);return}
 attachFile(s,f)
}
function importFiles(s,files){
 if(!files.length||s.gate!=='open'||s.confirm||s.mode!=='chat'||s.overlay&&s.overlay!=='files')return;
 openFiles(s);s.picker.importing=files.slice();nextImport(s)
}
function reviewFiles(s,submit){
 const v=current(s),idx=(v.files||[]).findIndex(f=>fileIssue(s,f));
 if(idx<0)return false;
 openFiles(s,'review');s.picker.submit=submit;s.picker.attachment=idx;return true
}
function changeFixture(s){
 const repo=workspace(s),files=current(s).files||[];
 const path=files.find(f=>f.origin==='repo')?.path||repo.tree[0].path;
 repo.versions[path]=(repo.versions[path]||1)+1;
 rememberFile(s);s.notice='Changed · '+fileName(path)
}
const rangeOf=p=>p.anchor==null?null:[Math.min(p.anchor,p.cursor)+1,Math.max(p.anchor,p.cursor)+1];
const pickerKeys=['ArrowUp','ArrowDown','PageUp','PageDown','Home','End'];
function selectRow(k,n,index,page=7){
 const step={ArrowUp:-1,ArrowDown:1,PageUp:-page,PageDown:page,Home:-n,End:n}[k]||0;
 return Math.max(0,Math.min(n-1,index+step))
}
function pickerKey(s,k,key){
 const p=s.picker,v=current(s),repo=workspace(s),files=v.files||[],mode=p.mode;
 if(/^F(?:[1-9]|10)$/.test(k)||k==='prefix')return false;
 s.fileNote='';
 if(k==='Escape'){
  if(p.importing&&mode==='preview'&&p.pending){p.mode='warning';return true}
  if(p.importing){s.overlay='';p.importing=null;return true}
  if(mode==='warning')p.mode=p.pending.back;
  else if(['preview','limit'].includes(mode))p.mode='list';
  else s.overlay='';
  return true
 }
 if(mode==='limit'){
  if(k==='Backspace')p.number=p.number.slice(0,-1);
  if(k.startsWith('fileInput:'))p.number=k.slice(10).replace(/\D/g,'').slice(0,8);
  if(/^\d$/.test(k)&&p.number.length<8)p.number+=k;
  if(k==='Enter'&&+p.number>0){if(!quickPref(s,'context.attachment_warning',+p.number,'agent'))return true;rememberFile(s);p.mode='list'}
  return true
 }
 if(mode==='attachments'){
  if(k.startsWith('removeAt:')){p.pick=+k.slice(9);k='Delete'}
  if(k==='Delete'||k==='Backspace'){
   v.files=files.filter((_,i)=>i!==p.pick);
   if(!v.files.length)s.overlay='';
   p.pick=Math.max(0,Math.min(p.pick,v.files.length-1))
  }else if(k==='@'||k==='Enter')openFiles(s);
  else p.pick=selectRow(k,files.length,p.pick);
  return true
 }
 if(mode==='review'){
  if(!files[p.attachment]){s.overlay='';return true}
  const item=files[p.attachment],supported=fileSupported(s,item),live=item.origin==='repo'?currentSource(s,item.path):null;
  const fresh=live&&snapshot(live,item.range);
  if(k==='Delete'||k==='removeChanged'||k.toLowerCase()==='d'){
   v.files=files.filter(f=>f!==item);s.overlay='';s.notice='Attachment removed';return true
  }
  if(supported&&(k.toLowerCase()==='k'||k==='keepSnapshot'||fresh&&(k.toLowerCase()==='r'||k==='refreshSnapshot'))){
   const keep=k.toLowerCase()==='k'||k==='keepSnapshot';
   v.files=files.map(f=>f!==item?f:keep?{...item,verify:false,accepted:live?.version}:fresh);
   s.overlay='';key(p.submit)
  }
  return true
 }
 if(mode==='redrop'||mode==='import'){
  if(mode==='redrop'&&(k==='r'||k==='R'))attachFile(s,p.source);
  if(k==='k'||k==='K'){
   if(mode==='redrop')v.files=files.map(a=>a.origin==='drop'&&a.path===p.source.path?{...a,verify:false}:a);
   nextImport(s)
  }
  if(mode==='import'&&k==='Enter')insertReference(s,snapshot(p.source));
  return true
 }
 if(mode==='warning'){
  const {f,range,item}=p.pending;
  if(k.startsWith('warn:')){p.pick=+k.slice(5);k='Enter'}
  if(pickerKeys.includes(k))p.pick=selectRow(k,f.kind==='text'?3:2,p.pick);
  if(k==='Enter'){
   if(p.pick===0)insertReference(s,item);
   else if(p.pick===1&&f.kind==='text')previewFile(s,{...f,range},true);
   else attachFile(s,f,range,true)
  }
  return true
 }
 if(mode==='preview'){
  const f=p.source,isText=f.kind==='text';
  if(k===' '||k==='Space'){if(p.importing)p.mode='warning';else p.mode='list';return true}
  if(k.startsWith('line:')&&isText){p.cursor=+k.slice(5);if(p.anchor==null)p.anchor=p.cursor}
  if(pickerKeys.includes(k))p.cursor=selectRow(k,p.lines.length,p.cursor,11);
  if(k==='ArrowLeft'||k==='ArrowRight')p.offset=Math.max(0,Math.min(Math.max(0,p.lines[p.cursor].length-58),p.offset+(k==='ArrowLeft'?-20:20)));
  if(isText&&(k.toLowerCase()==='v'||k==='markLines'))p.anchor=p.anchor===null?p.cursor:null;
  if(isText&&k==='allLines')p.anchor=null;
  p.top=Math.min(Math.max(0,p.lines.length-12),Math.max(0,Math.min(p.cursor,Math.max(p.top,p.cursor-11))));
  const range=isText?rangeOf(p):null;
  if(k==='Tab')attachFile(s,f,range);
  if(k==='Enter')insertReference(s,snapshot(f,range));
  return true
 }
 const list=fileMatches(s);
 if(k.startsWith('chooseItem:')){s.fileIndex=+k.slice(11);k='Enter'}
 if(k.startsWith('selectFile:')){focusFiles(s,+k.slice(11));return true}
 const f=list[s.fileIndex];
 if(k==='!'||k==='revealIgnored'){p.ignored=!p.ignored;focusFiles(s);return true}
 if(k==='~'||k==='fileLimit'){p.mode='limit';p.number='';return true}
 if(k==='ArrowLeft'){
  p.dir=p.dir.replace(/[^/]+\/$/,'');p.browse=true;s.fileTerm='';focusFiles(s);return true
 }
 if(k==='ArrowRight'&&f){
  p.dir=f.kind==='dir'?f.path:f.path.slice(0,f.path.lastIndexOf('/')+1);
  p.browse=true;s.fileTerm='';focusFiles(s);return true
 }
 if(pickerKeys.includes(k)){s.fileIndex=selectRow(k,list.length,s.fileIndex);return true}
 if(k==='Tab'||k==='Enter'||k===' '||k==='Space'){
  if(!f)return true;
  if(!f.value){s.fileNote='Invalid line range';return true}
  if(k==='Enter')insertReference(s,f.value);
  else if(k==='Tab')attachFile(s,f);
  else if(f.kind==='dir')pickerKey(s,'ArrowRight',key);
  else previewFile(s,f);
  return true
 }
 if(k==='Backspace'&&!s.fileTerm){
  if(p.dir)pickerKey(s,'ArrowLeft',key);else s.overlay='';return true
 }
 if(k.startsWith('paste:'))k='fileInput:'+s.fileTerm+k.slice(6);
 if(k==='Backspace'||k.startsWith('fileInput:')||k.length===1){
  s.fileTerm=cleanText(k==='Backspace'?s.fileTerm.slice(0,-1):k.startsWith('fileInput:')?k.slice(10):s.fileTerm+k);
  focusFiles(s)
 }
 return true
}

// Render in the same 76 × 24 cells as the transcript and composer.
function drawFiles(s,{box,band,put,right,end,clip,line,frame,field,button,main,background}){
 const v=current(s),p=s.picker,r=workspace(s),files=v.files||[],count=files.length;
 const total=fileCost(attachmentTokens(files)),what=count+' attached · '+total+' tokens';
 const help=(x,key,action,color=dim)=>put(x,16,key,color,1,null,action);
 const back=()=>end(16,'Esc Back',dim,'Escape');
 const warning=(msg)=>put(5,14,clip(msg,65),amber,1);
 if(p.mode==='limit'){
  frame('Attachment warning','This agent · '+v.root,amber);
  put(6,8,'Warn before attaching more than this many tokens per file.',fg);
  put(6,10,'Current limit',dim);put(24,10,fileNumber(r.limit)+' tokens',sky);
  put(6,12,'New limit',dim);put(24,12,p.number,fg,1);put(24+p.number.length,12,' ',base,0,mint);
  put(6,14,'Estimates use local file data.',dim);if(+p.number>0)help(6,'Enter Save','Enter',mint);back();return
 }
 if(p.mode==='attachments'){
  frame('Draft attachments',what,purple);
  put(5,6,'Selected content',dim);end(6,'Tokens',dim);
  const start=Math.max(0,Math.min(p.pick-3,count-7));
  files.slice(start,start+7).forEach((f,i)=>{
   const id='removeAt:'+(start+i),y=7+i;
   line(y,start+i===p.pick,'');put(6,y,fileGlyph(f),sky);
   put(9,y,clip(f.label,44),fileIssue(s,f)?amber:fg);put(55,y,fileCost(f.tokens),dim);end(y,'× Remove',amber,id)
  });
  const selected=files[p.pick];if(selected&&fileIssue(s,selected))warning(fileIssue(s,selected));
  help(5,'↑ ↓ Choose','');help(20,'Del Remove','Delete',amber);help(36,'@ Add files','@',sky);back();return
 }
 if(['review','import','redrop'].includes(p.mode)){
  const review=p.mode==='review',f=review?files[p.attachment]:p.source;
  const issue=review?fileIssue(s,f):p.mode==='redrop'?'File changed':'Unsupported attachment';
  frame('Review attachment',options[choice(s)].name,amber);
  put(6,8,fileGlyph(f),sky);put(9,8,clip(f.label||f.path,59),fg,1);put(6,10,issue,amber,1);
  const fresh=review&&f.origin==='repo'&&currentSource(s,f.path);
  const updated=fresh&&snapshot(fresh,f.range);
  if(fileSupported(s,f)){
   put(6,12,clip(!review?'Use the dropped file or keep the attached copy.':updated?
    'Saved '+fileCost(f.tokens)+' tokens    Latest '+fileCost(updated.tokens)+' tokens':
    'Drop the current file again to refresh, or keep this copy.',62),dim);
   if(!review||updated)help(5,'R Refresh',review?'refreshSnapshot':'r',sky);
   help(20,'K Keep snapshot',review?'keepSnapshot':'k',mint);
   if(review)put(6,14,'Your choice continues the pending submission.',dim)
  }else{
   put(6,12,'This model cannot use that format. You can reference its path.',dim);
   if(!review){help(5,'Enter Reference','Enter',mint);help(25,'K Skip','k',dim)}
  }
  if(review)help(40,'D Remove','removeChanged',amber);end(16,'Esc Cancel',dim,'Escape');return
 }
 if(p.mode==='warning'){
  const f=p.pending.item;
  frame('Large attachment',fileCost(f.tokens)+' tokens',amber);
  put(6,7,clip(f.label,64),fg,1);put(6,8,'Warning limit  '+fileNumber(r.limit)+' tokens',dim);
  const choices=[['Reference only','Add the path to your prompt']];
  if(f.kind==='text')choices.push(['Select lines','Preview and mark a smaller range']);
  choices.push([f.range?'Attach range':'Attach entire file','Include '+fileCost(f.tokens)+' tokens']);
  choices.forEach(([title,note],i)=>{
   const y=10+i*2,id='warn:'+i,on=i===p.pick;
   line(y,on,id);put(7,y,title,on?sky:fg,1);put(30,y,note,dim)
  });
  help(5,'↑ ↓ Choose','');help(20,'Enter Apply','Enter',mint);back();return
 }
 if(p.mode==='preview'){
  main(true);for(let y=1;y<=18;y++)band(y,0,76,base);
  box(1,18,sky,night);put(4,1,' Preview ',sky,1,base);right(1,' '+clip(p.source.path,49)+' ',fg,1,base,'',71);
  const range=rangeOf(p),isText=p.source.kind==='text';
  const snap=snapshot(p.source,range),supported=fileSupported(s,p.source);
  put(5,2,range?(range[0]===range[1]?'Line '+range[0]:'Lines '+range.join('–')):isText?p.lines.length+' lines':p.source.kind.toUpperCase(),mint,1);
  end(2,supported?fileCost(snap.tokens)+' tokens':'Reference only',supported?dim:amber);
  if(isText){
   const top=Math.max(0,Math.min(p.top,p.lines.length-12));
   p.lines.slice(top,top+12).forEach((t,i)=>{
    const n=top+i+1,marked=range&&n>=range[0]&&n<=range[1],on=n-1===p.cursor;
    const y=i+4;band(y,4,68,on?cursorBG:marked?pine:night,'line:'+(n-1));
    put(4,y,on?'❯':' ',sky,1);right(y,String(n).slice(-5),marked?mint:on?sky:dim,on,null,'',10);
    put(11,y,'│',marked?mint:rule);put(13,y,clip(t.slice(p.offset),58),marked?mint:on?sky:fg,on)
   });
   put(5,16,'↑ ↓ Move   ← → Pan   PgUp PgDn',dim);
   end(16,range?'V Clear range':'V Mark lines',purple,'markLines')
  }else{
   put(6,7,fileGlyph(p.source),sky);put(9,7,clip(p.source.path,58),fg,1);
   put(9,9,p.source.origin==='drop'?fileNumber(p.source.bytes)+' bytes':clip(p.source.body,55),dim)
  }
  put(5,17,'Enter Reference',mint,1,null,'Enter');if(supported)put(26,17,'Tab Attach',sky,1,null,'Tab');
  end(17,'Esc Back',dim,'Escape');return
 }
 background();
 for(let y=6;y<=18;y++)band(y,0,76,base);
 box(6,18,sky,night);
 const symbols=s.fileTerm.startsWith('#'),list=fileMatches(s),f=list[s.fileIndex];
 const start=Math.max(0,Math.min(s.fileIndex-3,list.length-7));
 put(4,6,symbols?' @  Symbols ':' @  Files ',sky,1,base);
 right(6,' '+(s.indexOff?'Filesystem':'zexplore')+' · '+clip(p.dir||v.root,30)+' ',dim,0,base,'toggleIndex',72);
 put(5,7,'',sky);const text='@'+s.fileTerm.slice(-37);put(8,7,text,fg,1);
 if(!s.fileTerm)put(11,7,'File, #symbol or mcp/ resource',dim);
 put(8+text.length,7,' ',base,0,sky);end(7,list.length>7?(start+1)+'–'+(start+7)+' / '+list.length:list.length+(list.length===1?' match':' matches'));
 put(7,8,!s.fileTerm&&!p.browse?'Recent & modified':symbols?'Definition':'Path',dim);
 put(53,8,'Git',dim);end(8,'Tokens');
 list.slice(start,start+7).forEach((row,i)=>{
  const idx=i+start,y=i+9,on=idx===s.fileIndex;
  const checked=row.value&&files.some(a=>fileId(a)===fileId(row.value)||!row.range&&a.origin===row.origin&&a.path===row.path);
  line(y,on,'selectFile:'+idx);put(5,y,checked?'✓':' ',mint,1);
  put(7,y,fileGlyph(row),row.kind==='dir'?amber:row.symbol?purple:sky,1);
  const label=row.symbol||row.path,t=clip(label,42),dir=row.symbol?0:row.path.lastIndexOf('/')+1;
  put(10,y,t,on?fg:dim);
  if(dir<t.length)put(10+dir,y,t.slice(dir),on?sky:fg,on);
  if(row.symbol)put(11+t.length,y,clip(fileName(row.path)+':'+row.range[0],40-t.length),dim);
  for(const n of row.marks)if(n<t.length)put(10+n,y,t[n],on?base:mint,1,on?mint:pine);
  put(54,y,row.git||'·',row.git==='M'?amber:row.git==='A'?mint:dim);
  const cost=row.kind==='dir'?'→':!row.value?'Bad range':fileSupported(s,row)?fileCost(row.value.tokens):'Ref only';
  end(y,cost,row.kind==='dir'?sky:!row.value||!fileSupported(s,row)||row.value.tokens>r.limit?amber:dim)
 });
 if(!list.length)put(6,11,symbols&&s.indexOff?'Symbols need zexplore. Enable the index to search definitions.':'No matching files.',dim);
 const msg=s.fileNote||(f&&!f.value?'Invalid line range':f&&f.kind!=='dir'&&!fileSupported(s,f)?'Reference only':what);
 band(16,4,68,navy);
 put(5,16,clip(msg,32),s.fileNote||msg!==what?amber:mint,1,null,'attachments');
 put(39,16,p.ignored?'! Hide ignored':'! Show ignored',dim,0,null,'revealIgnored');
 end(16,'~ '+fileNumber(r.limit)+' limit',dim,'fileLimit');
 put(5,17,'Enter Ref',mint,1,null,'Enter');
 if(f?.kind==='dir')put(17,17,'→ Open',sky,1,null,'ArrowRight');
 else if(f?.value&&fileSupported(s,f))put(17,17,'Tab Attach',sky,1,null,'Tab');
 put(30,17,'Space Preview',purple,1,null,'Space');put(46,17,'← → Browse',dim);end(17,'Esc Draft',dim,'Escape')
}
function attachmentStrip(s,v,y,{band,put,right,clip}){
 const files=v.files;
 if(!files?.length)return;
 const issue=files.some(f=>fileIssue(s,f));
 band(y,2,72,navy,'attachments');
 if(y===19&&!s.min){put(2,y,'╭',mint);put(73,y,'╮',mint)}
 put(3,y,'',purple,1);let x=5;
 for(let i=0;i<files.length;i++){
  const f=files[i],name=clip(fileName(f.label),22);
  if(i>1||x+name.length>42){put(x,y,'+'+(files.length-i)+' more',sky,1);break}
  x=put(x,y,name,fileIssue(s,f)?amber:purple,1)+2
 }
 right(y,clip((issue?'! ':'')+fileCost(attachmentTokens(files)),12),issue?amber:dim,0,null,'attachments',61);
 right(y,'× Remove',dim,0,null,'removeFile',72)
}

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

// Offline fixtures only. No sockets, executables, credential reads or provider API.
const extDefs=[
 {id:'cargo',name:'Cargo',plugin:true,source:'Bundled · v1.0',desc:'Replay the last test log without running the tests again.'},
 {id:'docs',name:'Documentation',source:'Local · zcage',target:'docs-mcp --stdio',desc:'Search the manual or add @mcp/docs/csv.md to your prompt.',
  read:'search_docs read_page',prompt:'docreview'},
 {id:'github',name:'GitHub',source:'Remote · HTTPS',target:'github.example/mcp',desc:'Issue search and lookup allowed. Creating an issue asks first.',
  read:'get_issue search_issues',write:'create_issue close_issue delete_branch',hidden:'list_issues get_pull list_pulls get_commit list_branches get_file search_code list_labels get_release',extra:'merge_pull add_comment create_branch create_pull'},
 {id:'linear',name:'Linear',source:'Remote · HTTPS',target:'linear.example/mcp',auth:true,desc:'Connect a sample account to access Linear issues.',read:'list_issues',write:'create_issue'},
 {id:'release',name:'Release notes',plugin:true,source:'Package · v1.0',desc:'Create a release draft from the last test result.',off:true},
 {id:'zc',name:'zc',source:'Local · zcage',target:'zc mcp',desc:'Read the board and inbox. Messages require a separate approval.',read:'show_board read_inbox',write:'send_message claim_task'},
 {id:'local',name:'Build summary',source:'Local · zcage',target:'./plugins/build-summary',plugin:true,optional:true,desc:'A local /usage command becomes /local.usage to avoid a collision.'},
 {id:'tracker',name:'Tracker',source:'Remote · HTTPS',target:'tracker.example/mcp',optional:true,read:'list_tasks',desc:'Imported sample server. No credentials imported.'},
 {id:'manual',name:'Handbook',source:'Local · zcage',target:'handbook-mcp --stdio',optional:true,read:'find_page',desc:'Imported local handbook server. Review launch before use.'},
 {id:'project',name:'Project tools',source:'Project · zcage',target:'./tools/reports --stdio',optional:true,read:'list_reports',desc:'This checkout suggests a local process. Review before launch.'}
].sort((a,b)=>a.name.localeCompare(b.name));
const extById=Object.fromEntries(extDefs.map(e=>[e.id,e]));
for(const e of extDefs){
 e.key=(e.plugin?'plugins.':'mcp.')+e.id+'.enabled';
 e.tools=['read','write','hidden','extra'].flatMap(group=>(e[group]||'').split(' ').filter(Boolean).map((name,i)=>({
  name,key:'mcp.'+e.id+'.tools.'+name,write:group==='write'||group==='extra',
  access:group==='read'?'Allowed':group==='write'&&(i===0||e.id==='zc')?'Ask':'Hidden'
 })))
}
function registerExtensions(){
 for(const e of extDefs){
  if(e.id!=='cargo')pref(e.plugin?'Plugins':'MCP',e.key,e.name+' enabled',toggleValues,!e.off&&!e.optional,e.desc,'server plugin extension '+e.name,'saru','a!');
  for(const t of e.tools)pref('MCP',t.key,e.name+' · '+t.name,t.write?['Hidden','Ask']:['Hidden','Ask','Allowed'],t.access,
   t.write?'External writes require a decision for every call.':'Permit reads only within the approved demo destination.',e.name+' tool access','saru','a!')
 }
 pref('Plugins','plugins.release.hook','Suggest release notes',toggleValues,false,'Offer a draft after test runs. Nothing is submitted.','hook','saru','a!');
 pref('Plugins','plugins.cargo.indicator','Cargo status',toggleValues,false,'Show the latest test outcome in the transcript header.','indicator','saru','a!')
}
const extEnabled=(v,e)=>prefValue(v,e.key);
const extVisible=(v,e)=>!e.optional||extEnabled(v,e)||prefSource(v,e.key)!=='base'||v.ext?.connections[e.id]?.added;
function extState(v){
 return v.ext??={connections:{},calls:[],loaded:{},results:0,catalogue:0}
}
function extConn(v,e){
 return extState(v).connections[e.id]??={auth:!e.auth,trust:!e.optional,version:1,logs:[],live:false}
}
function extLog(c,text){c.logs.unshift(text);c.logs.length=Math.min(12,c.logs.length)}
function extStatus(v,e){
 const c=extConn(v,e);
 if(!extEnabled(v,e))return prefLocked(v,e.key)?'Locked':'Off';
 if(!c.trust)return 'Review';
 if(c.disconnected)return 'Offline';
 if(!c.auth)return 'Sign in';
 if(c.retry)return 'Retrying';
 return e.plugin||c.live?'Ready':'On demand'
}
const extAvailable=(v,e)=>['Ready','On demand'].includes(extStatus(v,e));
function extAccess(v,t,role=''){
 if(role&&(t.write||role==='Test'&&!t.key.startsWith('mcp.docs.')))return 'Hidden';
 return prefValue(v,t.key)
}
function extResources(s){
 const v=current(s),e=extById.docs;
 if(!extAvailable(v,e)||extAccess(v,e.tools[1])!=='Allowed'||s.policyHold||cageStatus(v))return [];
 return ['csv','testing'].map((key,i)=>({path:'mcp/docs/'+key+'.md',root:v.root,kind:'text',origin:'mcp',git:'MCP',version:1,recent:-1,
  body:i?'# Testing exports\nRun the export suite and inspect the quoted-name case.':'# CSV export\nQuote fields containing commas.\nDouble embedded quotes.\nPreserve the original column order.'}))
}
const extCommands=s=>{
 const v=current(s),rows=[['Plugins & MCP','plugins','','integrations servers extensions'],['MCP servers','mcp','','integrations connections tools']];
 if(extAvailable(v,extById.docs))rows.push(['Draft a docs review','docreview','Docs MCP','prompt manual']);
 if(extAvailable(v,extById.release))rows.push(['Draft release notes','notes','Notes plugin','changes']);
 if(extAvailable(v,extById.local))rows.push(['Inspect build summary','local.usage','Build plugin','local usage']);
 return rows
};
const extActions=[
 ['github','Inspect the GitHub connection.'],['issue','Review a simulated GitHub issue before posting.'],['search','Search for matching GitHub issues.'],['docs','Fetch a long documentation result.'],['linear','Sign in to the sample Linear account.'],['zc','Inspect the local zc server.'],['usage','See estimated MCP context usage.'],['drop','Drop a connection during a safe read.'],['interrupt','Lose the response to an approved issue write.'],['expire','Expire the Linear account.'],['change','Change the GitHub endpoint and review trust.'],['capabilities','Review changed GitHub permissions.'],['executable','Review a changed zc executable.'],['project','Review a repository-suggested server.'],['import','Preview a sample server configuration.']
];
function registerExtCommands(){
 for(const alias of ['mcp','plugins'])argumentProviders[alias]={label:alias==='mcp'?'MCP servers':'Plugins',verb:'Open',empty:'No matching action.',
  suggest:()=> (alias==='mcp'?extActions:[['add','Review a local plugin or package.'],['import','Preview individual servers.'],['update','Review a sample Cargo update.']]).map(([name,note])=>({name,note})),
  run:(s,a)=>extOpen(s,a.name)}
}
function extPush(s,page,extra={}){
 const p=s.extPanel;
 p.stack.push(p.view);p.view={page,pick:0,query:'',...extra};p.note=''
}
function extPop(s){
 const p=s.extPanel;p.note='';
 if(p.stack.length)p.view=p.stack.pop();else s.overlay=''
}
function extDetail(s,e){extPush(s,'detail',{e})}
function extDraft(s,id){
 const v=current(s),msg=id==='notes'?'Draft release notes for the latest export changes and test results.':'Check CSV quoting against @mcp/docs/csv.md and summarize any gaps.';
 replaceRange(v,v.cursor,v.cursor,(v.cursor?'\n':'')+msg);s.overlay='';s.focus=-1;s.notice='Prompt inserted · Review before sending'
}
function extOpen(s,action='plugins',role=''){
 const v=current(s);
 if(s.gate!=='open'||!s.provider||s.confirm)return;
 if(['approve','ask'].includes(s.overlay))s.waiting=s.overlay;
 s.overlay='extensions';s.mode='chat';s.focus=-1;s.notice='';
 s.extPanel={view:{page:'list',query:'',pick:0,filter:action==='plugins'?0:2},stack:[],role,note:''};
 const x=extState(v),g=extById.github,l=extById.linear;
 if(action==='plugins'||action==='mcp')return;
 if(action==='pending'&&x.pending){extPush(s,'approval',{...x.pending,pick:-1});return}
 if(action==='add'||action==='import'||action==='usage'){extPush(s,action,{selected:[]});return}
 if(action==='update'){extPush(s,'update',{e:extById.cargo});return}
 if(action==='issue'||action==='interrupt')return extRequest(s,g,g.tools[2],action==='interrupt');
 if(action==='search'||action==='drop')return extRequest(s,g,g.tools[1],false,action==='drop');
 if(action==='docs')return extRequest(s,extById.docs,extById.docs.tools[0]);
 if(action==='expire'){
  const c=extConn(v,l);c.live=c.auth=false;c.warning='Session expired';extLog(c,'Sign-in expired · account hidden');
  extDetail(s,l);return
 }
 if(action==='change'||action==='capabilities'||action==='executable'){
  const e=action==='executable'?extById.zc:g,c=extConn(v,e);
  c.change=action==='executable'?'Executable changed':action==='capabilities'?'Permissions changed':'Endpoint changed';
  if(action==='change')c.changed=true;
  if(action==='executable')c.binary=true;
  c.live=c.trust=false;c.retry=0;
  extLog(c,c.change+' · connection held');
  extCancel(s,v,e,c.change);extPush(s,'trust',{e});return
 }
 if(action==='project'){extPush(s,'trust',{e:extById.project,adding:true});return}
 if(Object.hasOwn(extById,action))extDetail(s,extById[action])
}
function extCancel(s,v,e,reason){
 const x=extState(v),c=extConn(v,e);
 if(x.pending?.e===e){journal(s,v,s.identity,'MCP',e.id+'.'+x.pending.t.name,'Canceled','Access changed',reason);delete x.pending}
 if(c.read){delete c.read;c.retry=0;extLog(c,'Read canceled · '+reason)}
}
const extTarget=(e,c)=>c.changed?'github-v2.example/mcp':c.binary?'zc-v2 mcp':e.target;
function extRoute(v,e){
 return e.id==='github'?'zestful-demo/'+prefSlug(v):e.id==='zc'?'ZSBX · demo board':e.id==='linear'?'Linear · demo workspace':e.target
}
function extArgs(v,e,t){
 if(t.name==='create_issue')return {title:'CSV export splits names containing commas',body:'The quoted-name regression test fails.'};
 if(t.name==='send_message')return {to:'rig-review',body:'Please review CSV quoting.'};
 if(t.name==='claim_task')return {task:'CSV-42'};
 if(t.name.includes('branch'))return {branch:'demo/csv-fix'};
 if(t.name==='add_comment')return {issue:42,body:'Regression reproduced.'};
 return t.name.startsWith('search')?{query:'CSV export'}:t.name.startsWith('list')||t.name.startsWith('show')||t.name==='read_inbox'?{}:{id:42}
}
function extBlock(s,v,e,t,role){
 const status=extStatus(v,e);
 if(s.policyHold)return 'Policy review pending';
 if(cageStatus(v))return 'Sandbox unavailable for this operation';
 if(t.write&&v.permission===1)return 'Plan mode blocks external writes';
 if(!extAvailable(v,e))return e.name+' · '+status;
 if(extAccess(v,t,role)==='Hidden')return 'Tool hidden by access rules';
 return ''
}
function extRequest(s,e,t,interrupt=false,drop=false){
 const v=current(s),x=extState(v),role=s.extPanel.role,c=extConn(v,e);
 const block=extBlock(s,v,e,t,role);
 if(block){
  journal(s,v,role||s.identity,'MCP',e.id+'.'+t.name,'Blocked','MCP access',block);
  extPush(s,'blocked',{e,t,block});return
 }
 if(x.pending){extPush(s,'approval',{...x.pending,pick:-1});s.extPanel.note='Resolve the pending request first.';return}
 const req={e,t,interrupt,drop,role,args:extArgs(v,e,t),target:extRoute(v,e)};
 if(t.write||extAccess(v,t,role)==='Ask'){
  x.pending=req;extPush(s,'approval',{...req,pick:-1});return
 }
 extRun(s,v,req)
}
function extRun(s,v,req,approved=false,background=false){
 const {e,t,interrupt,drop,role,target}=req,x=extState(v),c=extConn(v,e),id=e.id+'.'+t.name;
 const block=extBlock(s,v,e,t,role);
 if(block||!approved&&(t.write||extAccess(v,t,role)!=='Allowed')){
  const reason=block||'Approval required';
  journal(s,v,role||s.identity,'MCP',id,'Blocked','MCP access',reason);
  if(!background)extPush(s,'blocked',{e,t,block:reason});return
 }
 if(drop&&!t.write){
  c.read={...req,drop:false};c.retry=24;c.live=false;extLog(c,'Read interrupted · retry in 1s, then 2s');
  extPush(s,'connection',{e});return
 }
 c.live=true;c.disconnected=false;c.warning='';
 const unknown=interrupt&&t.write;
 const result=unknown?'Unknown':t.write?'Posted':'Read';
 const lines=unknown?['Outcome unknown. The response was lost.','Check the destination before taking further action.','No automatic retry was attempted.']:
  t.write?['Simulated external write · '+target,'Action · '+id,...Object.entries(req.args).map(([k,a])=>k+' = '+a),'Demo only · Nothing was transmitted.']:
  e.id==='docs'?['Manual · CSV export','Quote fields that contain commas. Escape quotes by doubling them.',...Array.from({length:90},(_,i)=>'Section '+(i+1)+' · CSV example '+(i+1)+' preserves embedded commas and the original column order.')]:
  e.id==='github'?['#42 · CSV export splits names containing commas','Open · export · demo repository','Reproduced with a two-column report.']:
  e.id==='zc'?['CSV-42 · Review CSV quoting','Assigned to rig-review · demo board']:['#42 · CSV regression','Open · demo result'];
 const full=estimated(lines.join('\n')),summary=full>180?lines.slice(0,2).join(' ')+' · Full result in F5.':lines.join('\n');
 const count=estimated(summary),before=extUsage(v).total;
 x.catalogue=32;x.loaded[id]??=estimated(JSON.stringify({name:id,description:e.desc,parameters:req.args}));x.results+=count;
 const audit=journal(s,v,role||s.identity,'MCP',id,result,approved?'User · Allow once':'MCP · Allowed read',
  unknown?'Response lost. Check destination. Never automatically retried.':(t.write?'Simulated write to ':'Simulated read from ')+target,{destination:target,account:'demo',retry:background});
 const row={cmd:id,owner:role||'MCP',state:unknown?'Unknown':'Done',exit:unknown?'Unknown':'Demo · OK',time:background?'3.0s':'0.2s',lines,summary,full,count,ext:e.id,audit:audit.id};
 x.calls.unshift(row);v.pct=(v.pct||0)+(extUsage(v).total-before)/1000;
 if(unknown)c.unknown=true;
 extLog(c,id+' · '+result+' · '+row.time);
 if(!background)extPush(s,'result',{e,row});
 else s.notice='MCP read recovered · F5 Output'
}
function extUsage(v){
 const x=v.ext,defs=Object.values(x?.loaded||{}).reduce((a,b)=>a+b,0),cat=x?.catalogue||0,results=x?.results||0;
 return {defs,cat,results,total:cat+defs+results}
}
function extPendingBlocked(v,e){
 const req=v.ext?.pending;
 return req?.e===e&&(extAccess(v,req.t,req.role)==='Hidden'||v.permission===1&&req.t.write)
}
function extTick(s,v){
 if(!v.ext)return;
 for(const [id,c] of Object.entries(v.ext.connections)){
  const e=extById[id];
  if(!extEnabled(v,e)){c.live=false;extCancel(s,v,e,'Disabled');continue}
  if(extPendingBlocked(v,e)||c.read&&extAccess(v,c.read.t,c.read.role)!=='Allowed'){
   extCancel(s,v,e,'Access changed');continue
  }
  if(c.retry&&--c.retry===16)extLog(c,'Transient failure · next retry in 2s');
  if(c.retry===0&&c.read){
   const r=c.read;delete c.read;extRun(s,v,r,false,true)
  }
 }
}
function extReset(v){if(v.ext)Object.assign(v.ext,{loaded:{},results:0,catalogue:0})}
function extIssue(v){
 if(v.ext?.pending)return v.ext.pending.e.name+' · Approval needed';
 for(const [id,c] of Object.entries(v.ext?.connections||{})){
  if(extEnabled(v,extById[id])&&(c.unknown||c.warning||c.retry||!c.trust))return extById[id].name+' · '+(c.unknown?'Outcome unknown · Check activity':c.warning||(c.retry?'Reconnecting…':'Review changes'))
 }
 return ''
}
function extSettings(s,key,why=false){
 const parent=s.extPanel,d=prefByKey.get(key),v=current(s);
 openSettings(s,key);s.settings.extensions=parent;
 if(why){const p=s.settings;p.inspect=!!parent.role;p.page='source';p.d=d;p.source=Math.max(0,prefRows(v,d).indexOf(prefSource(v,key)))}
 else chooseSetting(s,d)
}
function extResume(s,msg=''){
 s.overlay='extensions';s.extPanel=s.settings.extensions;s.extPanel.note=msg;
 const v=current(s);
 for(const e of extDefs){
  if(!extEnabled(v,e)){extCancel(s,v,e,'Disabled');extConn(v,e).live=false}
 }
}
function extOutput(s,row){
 setOutput(s,'B');s.agent=Math.max(0,commandRows(s).indexOf(row));s.tops[s.agent]=null;s.offsets[s.agent]=0
}
function extAudit(s,row){
 openPermissions(s,'record');s.perms.selected=row.audit
}
function extInstall(s,e,enabled=true){
 const v=current(s),c=extConn(v,e);
 if(s.policyHold||cageStatus(v)||prefLocked(v,e.key)){s.extPanel.note='Blocked by policy or sandbox state.';return false}
 try{
  commitPref(s,prefByKey.get(e.key),'session',enabled);
  c.added=true;c.trust=enabled;c.live=false;
  journal(s,v,s.identity,'MCP',e.name,enabled?'Enabled':'Added','User · This session',enabled?'Reviewed sample source and access.':'Imported inactive. Awaiting review.');
  return true
 }catch(err){s.extPanel.note=err.message;return false}
}
function extMenu(s){
 const p=s.extPanel,b=p.view,{page,e,t,query}=b,v=current(s),x=extState(v),c=e&&extConn(v,e),role=p.role;
 const go=(page,args={})=>extPush(s,page,{e,...args});
 const m={title:e?.name||'Plugins & MCP',info:role||s.identity+' · '+v.root,items:[],keys:[],action:'Open',note:'',color:sky};
 const item=(name,detail,run,help='',data={})=>m.items.push({name,detail,run,help,...data});
 const key=(k,label,run,color=purple)=>m.keys.push({k,label,run,color});
 const why=()=>extSettings(s,e.key,true);
 const open=()=>extDetail(s,e);
 const find=(str)=>query.trim().toLowerCase().split(/ +/).every(w=>str.toLowerCase().includes(w));
 const status=e&&extStatus(v,e),calls=e&&x.calls.filter(a=>a.ext===e.id);
 const access=t=>extAccess(v,t,role);
 const tools=e?.tools.filter(t=>access(t)!=='Hidden')||[];
 const toolWhy=tool=>{
  if(role&&access(tool)!==prefValue(v,tool.key)){
   go('restriction',{t:tool});return
  }
  extSettings(s,tool.key,true)
 };
 const tag=st=>st==='Ready'||st==='Allowed'?mint:['Off','Hidden','On demand'].includes(st)?dim:amber;
 const connect=()=>go('connection');
 const edit=()=>extSettings(s,e.key);
 const trust=()=>go('trust',{adding:!extEnabled(v,e)});
 const auth=()=>go('auth');
 const manage=()=>!c.trust?trust():!extEnabled(v,e)?edit():!c.auth?auth():connect();
 const test=()=>{
  if(s.policyHold||cageStatus(v)||!extAvailable(v,e)){p.note='Connection unavailable · '+status;return}
  c.live=true;extLog(c,'Health check · 42 ms · demo');p.note='✓ Connected in 42 ms · No tool definitions loaded by test'
 };
 if(page==='list'){
  const filters=['All','Plugins','MCP servers','Needs attention'];
  m.search='Find a plugin, server or tool…';m.action='Inspect';m.layout='list';m.info=(role?role+' · ':s.identity+' · ')+v.root;
  for(const d of extDefs){
   if(!extVisible(v,d)||role&&d.plugin)continue;
   const st=extStatus(v,d),dc=extConn(v,d),n=d.tools.filter(t=>access(t)!=='Hidden').length;
   if(b.filter===1&&!d.plugin||b.filter===2&&d.plugin||b.filter===3&&!dc.unknown&&!dc.warning&&!['Sign in','Review','Offline','Retrying'].includes(st))continue;
   if(!find([d.name,d.plugin?'plugin':'mcp',...d.tools.map(t=>t.name)].join(' ')))continue;
   const summary=d.plugin?'1 command':n+' tool'+(n===1?'':'s');
   item(d.name,d.plugin?'Plugin':'MCP server',()=>extDetail(s,d),dc.unknown?'Interrupted write · Check activity before trying again.':dc.warning||(!extEnabled(v,d)?'Disabled · Enter to review settings.':d.desc),
    {status:dc.warning||dc.unknown?'Attention':st,end:summary,color:dc.warning||dc.unknown?amber:tag(st),why:()=>extSettings(s,d.key,true)})
  }
  m.count=filters[b.filter]+' · '+m.items.length;
  key('Tab','Tab Filter',()=>{b.pick=0;b.filter=(b.filter+1)%4});
  if(!role)key('+','+ Add',()=>go('add'),mint)
 }else if(page==='detail'){
  m.info=(e.plugin?'Plugin':'MCP server')+' · '+v.root;
  m.top=[[status,e.plugin?e.source.split(' · v')[0]+' · 1.'+(c.version-1):e.source,c.auth?(e.plugin?'Demo':'alex · demo'):'No account'],['Source',prefScopes[prefSource(v,e.key)],role?'Role · '+role:prefLocked(v,e.key)?'Locked':'Access · '+v.root]];
  if(!extAvailable(v,e)&&!role)item(!c.trust?'Review source':!extEnabled(v,e)?'Enable':!c.auth?'Sign in':'Connection',status,manage,e.desc);
  if(!e.plugin){
   const n=Object.keys(x.loaded).filter(id=>id.startsWith(e.id+'.')).length;
   item('Tools',tools.length+' of '+e.tools.length+' available to '+(role||'this agent'),()=>go('tools'),n?n+' tool definitions loaded · F6 shows estimated costs.':'Tool definitions load on demand. None loaded yet.');
   item('Activity',calls.length?calls.length+' calls · '+calls[0].cmd:'No calls this session',()=>go('activity'),'Enter a result to inspect full output in F5.');
   if(!role&&extAvailable(v,e))item('Connection',c.retry?'Reconnecting…':'Account, health and diagnostics',connect,c.warning||e.target);
   if(!role&&e.id==='docs'&&extAvailable(v,e))item('Resources','@mcp/docs/ · 2 documents',()=>{openFiles(s);s.fileTerm='mcp/docs/';focusFiles(s)},'Space previews. Tab attaches a snapshot.')
  }else{
   const alias=({cargo:'replay',release:'notes',local:'local.usage'})[e.id];
   item('Command','/'+alias,()=>{if(!extAvailable(v,e)){manage();return}if(e.id==='cargo'){const a=cargoReplay.suggest(s)[0];if(a)cargoReplay.run(s,a);else p.note=cargoReplay.empty}else if(e.id==='release')extDraft(s,'notes');else go('build')},e.desc);
   if(e.id!=='local'){
    const k=e.id==='cargo'?'plugins.cargo.indicator':'plugins.release.hook';
    item(e.id==='cargo'?'Status indicator':'After tests',prefLabel(prefValue(v,k)),()=>extSettings(s,k),prefByKey.get(k).help)
   }
   item('Update',c.version===1?'1.1 available · Review changes':'Up to date',()=>go('update'),'Inspect the permission changes before updating.')
  }
  if(!role&&extEnabled(v,e))item('Settings','Enabled · '+prefScopes[prefSource(v,e.key)],edit,'Choose a scope. Existing sessions keep their own choices.');
  key('Space','Space Why',why)
 }else if(page==='tools'){
  m.title=e.name+'  /  Tools';m.layout='tools';m.action=role?'Inspect':'Access';m.search='Find a tool…';
  m.count=tools.length+' available · '+(e.tools.length-tools.length)+' hidden';
  for(const tool of e.tools){
   const a=access(tool),locked=prefLocked(v,tool.key);
   if(!find(tool.name+' '+a+' '+(tool.write?'write':'read')))continue;
   item(tool.name,tool.write?'Write':'Read',()=>role||locked?toolWhy(tool):extSettings(s,tool.key),
    locked?'Locked by organization policy.':a==='Hidden'?'Unavailable to this agent.':tool.write?'Review destination and outgoing data before any external write.':'Read from '+extRoute(v,e)+' · Enter to inspect access.',
    {t:tool,status:locked?'▣ '+a:a==='Ask'?'Ask each time':a,color:tag(a),why:()=>toolWhy(tool)})
  }
  key('r','Shift+R Try',()=>{const t=m.items[b.pick]?.t;if(t)extRequest(s,e,t)},amber);
  key('Space','Space Why',()=>m.items[b.pick]?.why())
 }else if(page==='connection'){
  m.title=e.name+'  /  Connection';m.info=status;
  m.top=[['Endpoint',extTarget(e,c),e.source],['Account',c.auth?'alex · demo':'Sign in','Credentials · Host']];
  if(!extEnabled(v,e)||!c.trust||!c.auth)item('Resolve',status,manage,e.desc);
  if(c.disconnected)item('Reconnect','On demand',()=>{c.disconnected=false;c.warning='';extLog(c,'Ready on demand')});
  else if(!c.retry)item('Test connection','Simulated health check',test,'Verify connection health without calling a tool.');
  item('Diagnostics',c.logs[0]||'No activity yet',()=>go('logs'),'Latency, connection events and redacted errors.');
  if(!c.disconnected)item('Disconnect',c.retry?'Cancels pending retry':'Stop using this session connection',()=>{
   extCancel(s,v,e,'Disconnected');c.live=false;c.disconnected=true;c.retry=0;extLog(c,'Disconnected');b.pick=0
  });
  if(c.auth&&e.source.startsWith('Remote'))item('Sign out','Forget this demo account',()=>{c.live=c.auth=false;extCancel(s,v,e,'Signed out');b.pick=0});
  if(c.retry)m.note='Retrying a safe read · '+Math.ceil(c.retry/8)+'s left';
  key('Space','Space Why',why)
 }else if(page==='activity'||page==='logs'){
  m.title=e.name+'  /  '+(page==='logs'?'Diagnostics':'Activity');
  if(page==='logs'){
   m.info='Redacted · Demo';m.action='Test';
   for(const line of c.logs)item(line,'',test,'Enter runs a connection test. No request bodies logged.')
  }else{
   m.action='Output';
   for(const row of calls)item(row.cmd,row.state+' · '+row.time,()=>extOutput(s,row),row.summary,{row});
   key('d','D Decision',()=>{const row=m.items[b.pick]?.row;if(row)extAudit(s,row)});
   if(c.unknown)key('v','V Reviewed',()=>{c.unknown=false;p.note='Warning cleared · Recorded outcome remains unknown.'},amber)
  }
  m.empty='No activity yet.'
 }else if(page==='result'){
  const r=b.row,unknown=r.state==='Unknown';
  m.title=unknown?'Outcome unknown':e.name+'  /  Result';m.info=r.cmd;m.color=unknown?amber:mint;
  m.text=[r.lines[0],r.lines[1],r.lines[2]||'', '',fileNumber(r.full)+' tokens in F5 · ~'+r.count+' in context'];
  m.note=unknown?'Verify at the destination. This write will never auto-retry.':r.full>r.count?'Only a summary entered context. Full result retained in F5.':'Demo result · No network request was made.';
  key('Enter','Enter Output',()=>extOutput(s,r),mint);key('d','D Decision',()=>extAudit(s,r));key('u','U Usage',()=>go('usage'),sky)
 }else if(page==='usage'){
  const u=extUsage(v);
  m.title='F6  MCP usage';m.info='Estimated · Active context';
  m.text=['Tool catalogue', 'Loaded definitions  ('+Object.keys(x.loaded).length+')','Tool results','','Total MCP context','Full results remain in F5.'];
  m.values=[u.cat,u.defs,u.results,null,u.total];m.note='Only selected tools load definitions. Repeated calls reuse them.';
  key('Enter','Enter Output',()=>{s.overlay='output';s.agent=localRows(s).length&&v.ext?.calls.length?localRows(s).length:0;s.output='A';s.backOutput=''},mint)
 }else if(page==='add'){
  m.title='Add a plugin or server';m.info='Offline workshop';
  for(const [id,title] of [['local','Local path'],['release','Reviewed package'],['project','From repository']]){
   const d=extById[id];item(title,d.target||'release-notes · 1.0',()=>go('trust',{e:d,adding:true}),d.desc)
  }
  item('Import MCP','Sample mcp.json · choose servers',()=>go('import',{selected:[]}), 'Preview individual entries. No credentials are imported.')
 }else if(page==='import'){
  m.title='Import MCP servers';m.info='Sample mcp.json';m.action='Toggle';
  for(const id of ['tracker','manual']){
   const d=extById[id],selected=b.selected.includes(id);
   item((selected?'✓ ':'  ')+d.name,d.target,()=>{b.selected=selected?b.selected.filter(k=>k!==id):b.selected.concat(id)},'Add disabled in this session. Review before first use.')
  }
  key('y','Y Import',()=>{
   const chosen=b.selected.filter(id=>!extVisible(v,extById[id]));
   if(!chosen.length){p.note='Choose at least one new server.';return}
   const count=chosen.filter(id=>extInstall(s,extById[id],false)).length;
   if(count){extOpen(s,'mcp');s.extPanel.note='✓ Imported '+count+' disabled · No credentials copied.'}
  },mint)
 }else if(page==='trust'||page==='update'||page==='auth'){
  const update=page==='update',login=page==='auth';
  m.title=login?'Connect '+e.name:update?'Review update':'Review source';m.info=e.name+' · Demo';m.color=amber;
  m.text=login?['Simulated browser sign-in','Account     alex · demo','Server      '+e.target,'','Credentials stay with the host.','No browser or real account will be opened.']:
   update?['Current     1.'+(c.version-1),'Available   1.1 · reviewed package','Changes     Updated command help','Access      No new permissions','Scope       This session']:
   ['Source      '+(c.change||e.source),'Target      '+(extTarget(e,c)||'release-notes · v1.0'),'Scope       This session','Access      '+(e.plugin?'Drafts and local test results':e.tools.length+' tools · writes always ask'),e.source.startsWith('Remote')?'Transport   Separate remote service':'Isolation   Simulated zcage',c.change==='Permissions changed'?'Requests issue write access. Each write still requires approval.':e.desc];
  m.note=login?'Y completes the simulated sign-in.':update?'No automatic installation. Review each change.':'Review this source separately from repository trust.';
  key('y',login?'Y Complete sign-in':update?'Y Update':'Y Trust & enable',()=>{
   if(s.policyHold||cageStatus(v)||prefLocked(v,e.key)){p.note='Blocked by policy or sandbox state.';return}
   if(login){c.auth=true;c.disconnected=false;c.warning='';extLog(c,'Account connected · credentials hidden')}
   else if(update){c.version=2;extLog(c,'Updated to v1.1')}
   else if(b.adding){if(!extInstall(s,e))return}
   else {c.trust=true;c.live=false;c.warning='';extLog(c,'New source reviewed');journal(s,v,s.identity,'Trust',e.name,'Reviewed','User · This session','Approved simulated server change.')}
   extOpen(s,e.id);s.extPanel.note=login?'✓ Signed in · Demo':update?'✓ Updated to 1.1':'✓ Source reviewed'
  },mint)
 }else if(page==='restriction'){
  m.title='Why hidden?';m.info=role+' · '+e.name;m.color=purple;
  m.text=[t.name,'Parent     '+prefValue(v,t.key),'Role       '+role,'Effective  Hidden','',t.write?'Subagents cannot write to external services.':'Test workers only read documentation.'];
  m.note='Role restrictions can only narrow parent access.'
 }else if(page==='blocked'){
  m.title='Tool unavailable';m.info=e.name;m.color=amber;m.text=[t.name,b.block,'','Other work can continue.'];m.note='Review access or connection details.';
  key('Enter','Enter Inspect',open,mint)
 }else if(page==='build'){
  m.title='Build summary';m.info='/local.usage';m.text=['Built-in /usage remains available.','',...commandRows(s).slice(0,4).map(r=>r.cmd+' · '+r.state)];m.note='Build summary plugin · Local demo'
 }
 return m
}
function extDecision(s,k){
 const p=s.extPanel,b=p.view,v=current(s),x=extState(v),r=x.pending;
 if(!r||r.t!==b.t){extPop(s);p.note='Request no longer valid.';return}
 if(k==='Space'||k===' ')b.details=!b.details;
 if(k==='ArrowLeft'||k==='ArrowRight')b.pick=b.pick<0?(k==='ArrowLeft'?0:1):1-b.pick;
 if(k==='extAllow'||k==='extDeny')b.pick=k==='extAllow'?0:1;
 if(k!=='Enter'||b.pick<0)return;
 delete x.pending;extPop(s);
 if(b.pick===0)extRun(s,v,r,true);
 else{
  journal(s,v,r.role||s.identity,'MCP',r.e.id+'.'+r.t.name,'Denied','User · Denied','The tool was not called.');
  s.overlay='';s.notice='Denied · Nothing sent'
 }
}
function extKey(s,k){
 const p=s.extPanel,b=p.view;p.note='';
 if(k==='Escape'){
  if(b.page==='approval'&&p.stack.length===1){s.overlay='';return}
  if(p.fromUsage&&b.page==='usage'){s.overlay='usage';return}
  if(p.role&&b.page==='list'){s.overlay='workers';return}
  extPop(s);return
 }
 if(b.page==='approval'){extDecision(s,k);return}
 const m=extMenu(s),items=m.items;b.pick=Math.max(0,Math.min(b.pick,items.length-1));
 if(k.startsWith('extRow:')){b.pick=+k.slice(7);k='Enter'}
 const hot=m.keys.find(a=>a.k===(k===' '?'Space':k.length===1?k.toLowerCase():k));
 if(hot&&(!m.search||hot.k!=='r'||k==='R')){hot.run();return}
 if(k==='Enter'){items[b.pick]?.run();return}
 if((k==='Space'||k===' ')&&items[b.pick]?.why){items[b.pick].why();return}
 if(m.search&&(k.length===1||k==='Backspace'||k.startsWith('extInput:')||k.startsWith('paste:'))){
  b.query=(k==='Backspace'?b.query.slice(0,-1):k.startsWith('extInput:')?k.slice(9):b.query+(k.startsWith('paste:')?k.slice(6):k)).slice(0,32);b.pick=0;return
 }
 b.pick=selectRow(k,items.length,b.pick,5)
}
function drawExtensions(s,{frame,put,band,field,line,end,clip}){
 const p=s.extPanel,b=p.view;
 const note=(text,c=fg)=>{band(14,4,68,navy);put(5,14,clip(text,65),c,1)};
 const back=()=>end(16,'Esc Back',dim,'Escape');
 if(b.page==='approval'){
  const {e,t,target,args,role}=b;
  frame('Approval request',e.name+' · MCP server',amber);
  band(6,4,68,wine);
  const title=t.name==='create_issue'?'Create an issue on '+e.name+'?':'Allow '+t.name+'?';
  put(5,6,title,amber,1);end(6,t.write?'External write':'External read',amber);
  put(5,8,'From',dim);put(18,8,(role||s.identity)+'  →  '+e.id+'.'+t.name,fg);
  put(5,9,'Destination',dim);put(18,9,clip(target,32),sky,1);end(9,'as alex · demo',fg);
  if(b.details){
   const raw=JSON.stringify(args);
   (raw.match(/.{1,64}/g)||[]).slice(0,3).forEach((l,i)=>put(5,11+i,l,purple))
  }else{
   Object.entries(args).forEach(([k,a],i)=>{put(5,11+i,k[0].toUpperCase()+k.slice(1),dim);put(18,11+i,String(a),fg,!i)});
   if(!Object.keys(args).length)put(5,11,'No arguments',dim)
  }
  note(p.note||(b.interrupt?'Demo · The connection will drop after dispatch.':t.name==='create_issue'?'Only the title and body will be posted. No files attached.':'Demo only · No files attached. No data leaves this app.'),amber);
  put(5,16,'← → Choose',dim);
  put(19,16,' Allow once ',b.pick===0?base:mint,1,b.pick===0?mint:night,'extAllow');
  put(33,16,' Deny ',b.pick===1?base:red,1,b.pick===1?red:night,'extDeny');
  put(43,16,b.details?'Space Summary':'Space Details',sky,1,null,'Space');back();return
 }
 const m=extMenu(s),list=m.items,at=Math.max(0,Math.min(list.length-1,b.pick)),top=m.search?8:m.top?9:7;
 const rows=14-top,start=Math.max(0,Math.min(at-2,list.length-rows));
 frame(m.title,m.info,m.color);
 if(m.search){
  field(b.query,m.search,m.count);
  if(m.layout==='list'){put(7,7,'Name',dim);put(26,7,'Type',dim);put(42,7,'Status',dim);put(57,7,'Provides',dim)}
  else{put(7,7,'Tool',dim);put(33,7,'Effect',dim);put(50,7,'Access',dim)}
 }
 m.top?.forEach(([a,h,z],i)=>{
  put(5,6+i,a,tagColor(a),!i);put(20,6+i,clip(h,28),fg);end(6+i,z,dim)
 });
 function tagColor(a){return a==='Ready'?mint:a==='Sign in'||a==='Review'?amber:dim}
 if(m.text){
  m.text.forEach((str,i)=>{put(5,7+i,clip(str,65),i===0?sky:fg,!i);if(m.values?.[i]!=null)end(7+i,'~'+fileNumber(m.values[i])+' tokens',i===4?mint:purple)})
 }else if(!list.length)put(6,10,m.empty||'No matches. Try a different filter.',dim);
 list.slice(start,start+rows).forEach((it,i)=>{
  const y=top+i,sel=start+i===at;
  line(y,sel,'extRow:'+(start+i));
  const col=m.layout==='tools'?33:m.layout==='list'?26:m.title.includes('Activity')?34:26;
  put(7,y,clip(it.name,it.detail?col-8:63),sel?sky:fg,sel);
  if(it.detail)put(col,y,clip(it.detail,70-col),sel?fg:dim);
  if(it.status)put(m.layout==='list'?42:50,y,it.status,it.color);
  if(it.end)put(57,y,it.end,dim)
 });
 note(p.note||m.note||list[at]?.help||'',p.note?p.note.startsWith('✓')?mint:amber:fg);
 let x=5;
 if(!m.text&&list.length){put(x,16,'↑ ↓',dim);x+=6;const str='Enter '+m.action;put(x,16,str,mint,1,null,'Enter');x+=str.length+3}
 for(const a of m.keys){put(x,16,a.label,a.color,1,null,a.k==='r'?'R':a.k);x+=a.label.length+3}
 back()
}

// A local, deterministic context selector. All project paths are fixtures.
const knowledgeNames={skills:'Skills',skill:'Activate a skill',instructions:'Instructions',init:'Initialize instructions',memory:'Memory',remember:'Save a memory',forget:'Forget a memory'};
const kbScope=['This agent in repo','This repository','My default','This session'];
const kbKinds=['instructions','skills','memory'];
const kbTitle=k=>k==='memory'?'Memory':knowledgeNames[k];
const kbDate=()=>new Date().toISOString().slice(0,10);
const kbSecret=t=>/(?:password|passphrase|secret|api[ _-]?key|access[ _-]?token|private key|bearer\s+|authorization:|sk-[\w-]{10}|gh[pousr]_|AKIA[A-Z0-9]{16}|[a-z]+:\/\/[^\s/]+:[^\s/]+@|[\w+\/-]{44,})/i.test(t);
const kbWord=t=>[...new Set((t.toLowerCase().match(/[a-z0-9]+/g)||[]).filter(w=>w.length>2&&!['the','for','use','and','with','this','that','our','from','are','always','before','when','you'].includes(w)).map(w=>w.replace(/s$/,'')))];
function kbRegister(){
 for(const [k,n] of Object.entries(knowledgeNames)){
  argumentProviders[k]={label:n,verb:'Open',freeText:k!=='skill',empty:'No matching skills.',
   suggest:(s,q)=>k==='skill'?[...kbSources(s).skills.map(a=>({name:a.id,note:a.desc,search:a.name})),{name:'create',note:'Draft a skill from the current work.'}]:[{name:q||n,value:q,note:k==='remember'?'Review the text and scope before saving.':'Open '+n.toLowerCase()+' with a filter.'}],
   run:(s,a)=>kbOpen(s,k,a.value??a.name)}
 }
 pref('Memory','memory.mode','Memory mode',['Suggest','Automatic','Off'],'Suggest','Suggestions require review. Automatic saves explicit preferences.','private remember learning','saru','!');
 pref('Skills','skills.auto','Automatic skills',toggleValues,true,'Select relevant trusted skills for the current task.','match','saru');
 for(const [i,k] of kbKinds.entries())pref('Context','context.'+k+'_budget',kbTitle(k)+' budget',[1,99999],[1600,900,400][i],'Estimated tokens. Required instructions are never truncated.','context tokens budget','saru')
}
function kbCommands(s){
 const out=Object.entries(knowledgeNames).map(([k,n])=>[n,k,'','guidance '+(k==='instructions'?'agents.md rules':'')]);
 if(!s.slash&&s.term.trim().length>1)for(const a of kbSources(s).skills)if(a.name.toLowerCase().includes(s.term.toLowerCase())||a.id.includes(s.term.toLowerCase()))out.push([a.name.slice(0,28),'skill '+a.id,'Skill',a.id]);
 return out
}
function kbStorageKey(s,v,i){return ['agent-'+s.identity+'-'+prefSlug(v),'repo-'+prefSlug(v),'user','session'][i]}
function kbStore(s,v,i){
 const name='zrig-knowledge-'+kbStorageKey(s,v,i)+'.md',session=i===3;
 const io=s.store?.knowledge||s.memoryPrefs.knowledge;
 const raw=session?v.kbLocal||'':io.read(name);
 const data={items:[],audit:[]};
 if(raw){
  const rows=raw.split('\n');
  if(rows.shift()!=='# zrig workshop')throw Error('Unknown memory format');
  for(const row of rows){
   if(row.startsWith('<!-- '))data.audit=JSON.parse(row.slice(5,-4));
   else if(row.startsWith('## '))data.items.push({...JSON.parse(row.slice(3)),text:''});
   else if(data.items.length)data.items.at(-1).text+=row.slice(2)+'\n'
  }
  for(const a of data.items)a.text=a.text.trimEnd()
 }
 return {data,save(){
  const text=['# zrig workshop','<!-- '+JSON.stringify(data.audit)+' -->',...data.items.flatMap(({text,...meta})=>['## '+JSON.stringify(meta),...text.split('\n').map(l=>'> '+l)])].join('\n');
  if(session)v.kbLocal=text;else io.write(name,text,raw)
 }}
}
function kbSave(s,a,op='Saved',v=current(s)){
 if(a.kind==='memory'&&prefValue(v,'memory.mode')==='Off')throw Error('Memory is off for this session.');
 if(kbSecret(a.text))throw Error('Possible credential · Remove it before saving.');
 const {data,save}=kbStore(s,v,a.scope);
 const old=data.items.find(r=>r.id===a.id);
 if(a.revision!==undefined&&old?.revision!==a.revision)throw Error('Entry changed · Reopen and review.');
 const item={...a,actor:s.identity,date:kbDate(),revision:Date.now()};
 if(op==='Forgot')Object.assign(item,{text:'',name:'',deleted:true});
 data.items=data.items.filter(r=>r.id!==item.id);data.items.push(item);
 data.audit.unshift({op,id:item.id,actor:s.identity,date:item.date,kind:a.kind});save()
}
function kbSources(s,v=current(s)){
 const root=prefSlug(v),csv=root==='zrig',mode=prefValue(v,'memory.mode'),audit=[],saved=[],issues=[];
 for(const scope of [3,0,1,2])try{
  const {data}=kbStore(s,v,scope);
  saved.push(...data.items.map(a=>({...a,scope})));audit.push(...data.audit.map(a=>({...a,scope})))
 }catch{issues.push('Storage unavailable · '+kbScope[scope])}
 const items=saved.filter(a=>!a.deleted);
 const entry=(kind,id,name,text,scope,extra={})=>({kind,id,name,text,scope,...extra});
 const memory=mode==='Off'?[]:[
  ...(csv?[entry('memory','csv','CSV fixture location','CSV edge cases live in tests/fixtures/reports/.',0),entry('memory','win','Windows test runner','Use winbuilder for Windows testing.',1),entry('memory','old','Old build command','Use cargo xtest to build the legacy tests.',1,{stale:true})]:[]),
  entry('memory','diff','Prefer concise diffs','Keep patch explanations concise.',2)
 ].filter(a=>!saved.some(b=>a.id===b.id)).concat(items.filter(a=>a.kind==='memory'));
 const instructions=[
  entry('instructions','personal','Personal defaults','Explain key decisions. Prefer concise diffs.',2,{path:'~/.zrig/AGENTS.md'}),
  entry('instructions','root','Project rules','Run the workspace tests before committing. Preserve existing APIs.',1,{path:'AGENTS.md'}),
  ...(csv?[entry('instructions','nested','Report tests','Run the CSV suite before the full workspace tests.',1,{path:'src/report/AGENTS.md'})]:[]),
  ...['CLAUDE','GEMINI'].map(n=>entry('instructions',n,n+'.md',n==='CLAUDE'?'Run only the CSV tests.':'Review CSV fixtures before changing the parser.',1,{path:n+'.md',legacy:true}))
 ].map(a=>items.find(b=>b.id===a.id&&b.kind==='instructions')||a);
 const skill=(id,name,src,match,text,scope=1)=>entry('skills',id,name,text,scope,{src,match,desc:text.split('\n')[0]});
 const skills=[skill('release','Prepare a release','Personal','release','Review the changelog and package versions.\nRun release checks before publishing.',2),
 ...(csv?[skill('review-exports','Review exports','Repository','csv export quoting','Review CSV quoting, column order and regression coverage.\nCheck embedded quotes, commas and newlines.\nCompare the CSV and JSON headers.')]:[]),
 ...(prefValue(v,'plugins.cargo.enabled')?[skill('rust-checks','Run Rust checks','Cargo plugin','cargo rust','Check formatting and run the relevant Rust tests.')]:[]),
 skill('changelog','Write a changelog','Built-in','changelog','Summarize changes by user impact.',2),
 skill('repo.release','Prepare a release','Repository','release','Verify the package manifest and the release tag.'),
 ...items.filter(a=>a.kind==='skills')];
 for(const a of skills){
  a.path=(a.scope===2?'~/':'')+'.zrig/skills/'+a.id+'/SKILL.md';
  a.trusted=!(a.id==='repo.release'||s.first&&a.src==='Repository'||v.kbUpdate===a.id)||v.kbTrust?.[a.id];
  a.disabled=items.find(b=>b.kind==='disable'&&b.id==='off-'+a.id)?.text==='off';
  if(a.id==='review-exports'&&v.kbUpdated)a.text+='\nVerify CRLF line endings.'
 }
 return {skills,instructions,memory,audit,issues}
}
function kbPlan(s,v=current(s),role=''){
 const src=kbSources(s,v),q=v.kbQuery??v.turns.at(-1)?.[0]??'',words=new Set(kbWord(q+' '+(role==='Test'?'csv tests':role==='Review'?'diff':'')));
 const report=/csv|export|src\/report/i.test(q);
 const seen=new Set(),used={},warnings=[...src.issues],rows={};
 for(const k of kbKinds){
  let n=0;
  const cap=prefValue(v,'context.'+k+'_budget');
  const list=src[k].map(a=>{
   const tokens=estimated(a.text),hits=kbWord(k==='skills'?a.match:a.text+' '+a.name).filter(w=>words.has(w));
   let reason='',state='',score=hits.length;
   if(k==='instructions'){
    if(a.legacy&&!a.adopted){state='Detected';reason='Review before adopting into the project instructions.'}
    else if(a.id==='nested'&&!report){state='Available';reason='Applies under src/report/ only.'}
    else reason=a.id==='nested'?'Working under src/report/.':a.path+' applies to this project.'
   }else if(k==='skills'){
    const manual=v.kbPin?.includes(a.id);
    if(!a.trusted)state='Review';
    else if(a.disabled||v.kbStop?.includes(a.id))state='Disabled';
    else if(role==='Test'&&!/rust|review-exports/.test(a.id))state='Excluded';
    else if(manual){score=100;reason='Selected explicitly for this task.'}
    else if(!score||!prefValue(v,'skills.auto'))state='On demand';
    else reason='Selected for '+hits.join(', ')+'.';
    if(!reason)reason=a.desc
   }else if(a.stale){state='Stale';reason='Review this old entry before reuse.'}
   else if(!score||role&&a.scope===0)state='Available';
   else reason='Matched '+hits.join(', ')+'.';
   return {...a,reason,state,tokens,score}
  });
  for(const a of [...list].sort((a,b)=>b.score-a.score)){
   if(a.state)continue;
   const key=a.text.trim().toLowerCase();
   if(seen.has(key)){a.state='Duplicate';a.reason='Already included from another source.';continue}
   if(k!=='instructions'&&n+a.tokens>cap){a.state='Omitted';a.reason='Over the '+cap+' token budget.';continue}
   seen.add(key);n+=a.tokens;a.state=k==='skills'?'Active':'In use';a.used=true
  }
  if(n>cap)warnings.push('Required instructions exceed budget · Kept in full');
  if(list.some(a=>a.state==='Omitted'))warnings.push(kbTitle(k)+' omitted · Budget reached');
  rows[k]=list;used[k]=n
 }
 const rules=rows.instructions.filter(a=>a.used).map(a=>a.text).join(' ');
 if(/only the CSV tests/i.test(rules)&&/workspace tests/i.test(rules))warnings.unshift('Conflict · CSV only vs workspace tests. Review instructions.');
 return {...rows,used,warnings,audit:src.audit,report}
}
function kbTurn(s,v,text){
 v.kbQuery=text;
 const p=kbPlan(s,v),active=p.skills.filter(a=>a.used);
 (v.kbEvents??={})[v.turns.length]=active.map(a=>a.name).join(' · ');
 const mode=prefValue(v,'memory.mode');
 if(mode!=='Off'){
  for(const a of p.memory.filter(a=>a.used))try{
   const db=kbStore(s,v,a.scope),r=db.data.items.find(b=>b.id===a.id);
   if(r&&r.last!==kbDate()){r.last=kbDate();db.save()}
   (v.kbLast??={})[a.id]=kbDate()
  }catch{}
  if(/^(?:i prefer |always |we always |we use )/i.test(text.trim())&&!kbSecret(text)&&!p.memory.some(a=>a.text===text)){
   const item=kbMemory(text,'User preference');
   if(mode==='Automatic')try{kbSave(s,item,'Auto saved',v);s.notice='Preference saved · /memory'}catch{v.kbSuggestion=item}
   else v.kbSuggestion=item
  }
 }
 v.kbWarning=p.warnings[0]
}
function kbMemory(text,origin='Explicit request'){
 return {kind:'memory',id:'m-'+Date.now().toString(36),name:flatText(text).slice(0,25),text,scope:0,origin}
}
function kbOpen(s,k,arg='',role=''){
 const v=current(s);
 if(['approve','ask'].includes(s.overlay))s.waiting=s.overlay;
 s.overlay='knowledge';s.mode='chat';s.focus=-1;
 const kind=({skill:'skills',init:'instructions',forget:'memory',remember:'memory'})[k]||k;
 const p=s.kb={kind,page:'list',filter:0,pick:0,q:arg,role,msg:'',scroll:0};
 if(k==='usage'){p.page='usage';p.q='';return}
 if(k==='remember'){
  p.q='';p.newMemory=true;p.a=kbMemory(arg);p.page='scope';if(!arg)kbEdit(s,p.a);return
 }
 if(k==='skill'){
  p.q='';
  if(arg==='create'){
   const prior=v.turns.at(-1),task=prior?.[0]||'Check the current change';
   kbEdit(s,{kind:'skills',id:'workflow-'+Date.now().toString(36),name:'',text:'Review '+flatText(task).slice(0,42)+'\nReproduce the problem.\n'+(prior?flatText(prior[1]).slice(0,180):'Verify the outcome.')+'\nRun the regression tests.',scope:0});return
  }
  const a=kbPlan(s).skills.find(a=>a.id===arg);
  if(a){p.a=a;p.page='detail';kbUse(s)}
 }
 if(k==='init'){
  p.q='';const a=kbPlan(s).instructions[1];kbEdit(s,a);setDraft(p.doc,a.text+'\nRun cargo test before submitting changes.');return
 }
 if(k==='forget'){p.forget=true;if(kbList(s).length===1){p.a=kbList(s)[0];p.page='delete'}}
}
function kbEdit(s,a){
 const p=s.kb;p.page='edit';p.a=a;p.doc={};setDraft(p.doc,a.text);p.scroll=0
}
function kbList(s){
 const p=s.kb,plan=kbPlan(s),q=p.q.toLowerCase().trim();
 return plan[p.kind].filter(a=>(!p.filter||(p.filter===1?a.used:!a.used))&&[a.name,a.path,a.id,a.text].join(' ').toLowerCase().includes(q))
}
function kbUse(s){
 const p=s.kb,v=current(s),a=p.a;
 if(!a.trusted){p.page='trust';return}
 if(a.disabled){p.msg='Disabled · D to change scope';return}
 v.kbPin=[...new Set([...(v.kbPin||[]),a.id])];v.kbStop=v.kbStop?.filter(id=>id!==a.id);
 const active=kbPlan(s).skills.find(x=>x.id===a.id);
 if(!active?.used){p.msg=active?.reason||'Unavailable';return}
 s.notice='Skill active · '+a.name;s.overlay=''
}
function kbFinish(s,msg){
 const p=s.kb;
 p.page='list';p.q='';p.pick=p.filter=p.scroll=0;p.msg=msg;p.forget=false;p.newMemory=false;
 current(s).kbWarning=kbPlan(s).warnings[0]
}
function kbKey(s,k){
 const p=s.kb,v=current(s),a=p.a,page=p.page,ch=k.length===1?k.toLowerCase():k;
 p.msg='';
 if(k==='Escape'){
  if(page==='usage'){s.overlay=p.role?'workers':'usage';return}
  if(page==='list'||p.direct&&page==='scope'){s.overlay='';return}
  if(page==='diff'){p.page='edit';return}
  if(page==='file'||page==='support'){p.page='detail';p.scroll=0;return}
  p.page='list';p.scroll=0;return
 }
 try{
  if(page==='usage'){
   if(!p.role&&['1','2','3'].includes(k))kbOpen(s,kbKinds[+k-1]);
   if(ch==='b'&&!p.role)openSettings(s,'budget');
   if(ch==='p'&&p.role){kbOpen(s,'remember','Use the Linux runner for CSV regression tests.');s.kb.a.origin=p.role+' proposal · Parent review'}
   return
  }
  if(page==='edit'){
   const d=p.doc;
   if(k==='kbSave'||k==='Enter'&&a.kind==='memory'){
    const text=d.draft.trim();if(!text)throw Error('Enter some text.');
    if(kbSecret(text))throw Error('Possible credential · Remove it before saving.');
    p.text=text;p.scroll=0;
    if(a.kind==='memory'&&(p.newMemory||!a.name)){p.a={...a,name:flatText(text).slice(0,25),text};p.page='scope';p.pick=0}
    else p.page='diff';
    return
   }
   if(k==='ArrowUp'||k==='ArrowDown')vertical(d,63,k==='ArrowUp'?-1:1);
   else if(!editText(d,k==='Enter'?'newline':k,true)&&k.length===1)replaceRange(d,d.cursor,d.cursor,k);
   return
  }
  if(page==='scope'||page==='disable'){
   if(k.startsWith('kbRow:')){p.pick=+k.slice(6);k='Enter'}
   p.pick=selectRow(k,4,p.pick);
   if(page==='scope'&&ch==='e'){kbEdit(s,a);return}
   if(k==='Enter'){
    if(page==='disable'){
     kbSave(s,{kind:'disable',id:'off-'+a.id,scope:p.pick,text:a.disabled?'on':'off'});
     v.kbPin=v.kbPin?.filter(id=>id!==a.id);kbFinish(s,'✓ Skill preference changed');return
    }
    kbSave(s,{...a,scope:p.pick});delete v.kbSuggestion;kbFinish(s,'✓ Saved · '+kbScope[p.pick])
   }
   return
  }
  if(['diff','delete','trust'].includes(page)&&ch==='y'){
   if(page==='trust'){
    (v.kbTrust??={})[a.id]=true;
    if(v.kbUpdate===a.id){v.kbUpdated=true;delete v.kbUpdate}
    p.a={...a,trusted:true};kbUse(s);return
   }
   if(page==='delete'){kbSave(s,a,'Forgot');kbFinish(s,'✓ Forgotten · Prior transcripts unchanged');return}
   const item={...a,text:p.text};for(const key of ['used','reason','state','tokens','score'])delete item[key];
   if(a.kind==='skills'){item.name=p.text.split('\n')[0].slice(0,28);item.desc=item.name;item.match=item.name;item.src='Personal';item.scope=2}
   if(a.kind==='memory'){item.name=flatText(p.text).slice(0,25);item.stale=false}
   if(a.legacy)item.adopted=true;
   kbSave(s,item,'Reviewed');kbFinish(s,'✓ Saved · Workshop copy');return
  }
  if(page==='detail'){
   if(ch==='e'&&a.kind!=='skills'){kbEdit(s,a);return}
   if(k==='Delete'&&a.kind==='memory'){p.page='delete';return}
   if(ch==='u'&&a.kind==='skills'){kbUse(s);return}
   if(ch==='d'&&a.kind==='skills'){p.page='disable';p.pick=3;return}
   if(ch==='f'&&a.kind==='skills'){p.page='support';p.scroll=0;return}
   if(ch==='a'&&a.legacy){kbEdit(s,a);p.text=a.text;p.page='diff';return}
   if(ch==='s'&&a.kind==='memory'){
    const root=kbPlan(s).instructions[1];kbEdit(s,root);p.text=root.text+'\n'+a.text;setDraft(p.doc,p.text);p.page='diff';return
   }
   if(k==='Enter'){p.page='file';p.scroll=0;return}
  }
  if(page!=='list'){
   p.scroll=selectRow(k,Math.max(1,kbLines(s).length-7),p.scroll,8);return
  }
  const rows=kbList(s);
  if(k.startsWith('kbRow:')){p.pick=+k.slice(6);k='Enter'}
  if(k==='Tab'){p.filter=(p.filter+1)%3;p.pick=0;return}
  if(k==='+'&&p.kind==='memory'){kbOpen(s,'remember');return}
  if(k==='+'&&p.kind==='skills'){kbOpen(s,'skill','create');return}
  if(k==='!'&&p.kind==='memory'){p.page='audit';return}
  if(k==='!'&&p.kind==='instructions'){p.page='merged';return}
  if(k==='~'&&p.kind==='memory'){openSettings(s,'memory.mode');return}
  if(k==='Enter'||k==='Space'||k===' '||k==='Delete'||['U','D','E'].includes(k)){
   if(!rows[p.pick])return;
   p.a=rows[p.pick];p.page=p.kind==='memory'&&(p.forget||k==='Delete')?'delete':'detail';
   if(['U','D','E'].includes(k)&&!p.forget)kbKey(s,k);
   return
  }
  if(k.length===1||k==='Backspace'||k.startsWith('paste:')||k.startsWith('kbInput:')){
   p.q=(k==='Backspace'?p.q.slice(0,-1):k.startsWith('kbInput:')?k.slice(8):p.q+(k.startsWith('paste:')?k.slice(6):k)).slice(0,32);p.pick=0;return
  }
  p.pick=selectRow(k,rows.length,p.pick,5)
 }catch(e){p.msg=e.message}
}
function kbLines(s){
 const {page,a,text}=s.kb,plan=kbPlan(s);
 let body='';
 if(page==='merged')body=plan.instructions.filter(r=>r.used).map(r=>r.path+'\n'+r.text).join('\n\n');
 else if(page==='audit')body=plan.audit.map(r=>r.date+'  '+r.actor+'  '+r.op+'  '+r.id).join('\n')||'No changes yet.';
 else if(page==='diff')body=(a.legacy||!a.name?'':'− '+a.text.replaceAll('\n','\n− ')+'\n')+'+ '+text.replaceAll('\n','\n+ ');
 else if(page==='support')body='references/checklist.md · Loaded on request\n\nReview changed paths and test evidence.\nHelper scripts require the normal sandbox and approval checks.';
 else if(a)body=a.kind==='skills'?'---\nname: '+a.id+'\ndescription: '+a.desc+'\n---\n'+a.text:a.text;
 return body.split('\n').flatMap(l=>flatText(l).match(/.{1,64}/g)||[''])
}
function kbDraw(s,{frame,field,line,put,end,band,clip}){
 const p=s.kb,{page,kind,a,role}=p,v=current(s),plan=kbPlan(s,v,role),who=s.identity+' · '+v.root;
 const label=kbTitle(kind),cost=n=>'~'+fileNumber(n)+' tokens';
 const note=(t,c=fg)=>{band(14,4,68,navy);put(5,14,clip(flatText(t||''),65),c,1)};
 const key=(x,t,k,c=sky)=>put(x,16,t,c,1,null,k);
 const scope=a=>a.src||kbScope[a.scope];
 const row=(y,name,val)=>{put(5,y,name,dim);put(19,y,clip(flatText(String(val)),50),fg)};
 if(page==='list'){
  const list=kbList(s),i=Math.min(p.pick,Math.max(0,list.length-1)),sel=list[i],start=Math.max(0,Math.min(i-2,list.length-5));
  frame(p.forget?'Forget a memory':label,who,sky);
  field(p.q.slice(-32),'Find '+label.toLowerCase()+'…',['All','In use','Other'][p.filter]+' · '+list.length);
  list.slice(start,start+5).forEach((r,j)=>{
   const y=8+j,on=i===j;line(y,on,'kbRow:'+(start+j));put(7,y,clip(r.name,25),on?sky:fg,on);
   put(34,y,clip(r.path&&kind==='instructions'?r.path:scope(r),23),dim);
   end(y,r.state,r.used?mint:['Review','Omitted','Stale'].includes(r.state)?amber:dim)
  });
  if(!list.length)put(6,9,kind==='memory'&&prefValue(v,'memory.mode')==='Off'?'Memory off · ~ Settings':'No matches. Try a different filter.',dim);
  if(sel)put(6,13,clip(flatText(sel.text),64),purple);
  note(p.msg||plan.warnings[0]||sel?.reason||cost(plan.used[kind])+' in context',p.msg||plan.warnings.length?amber:fg);
  key(5,p.forget?'Enter Review':'Enter Inspect','Enter',mint);key(20,'Space Why','Space');key(32,'Tab Filter','Tab',purple);
  if(kind==='skills'){key(44,'U Use','U');key(51,'+ Create','+')}
  if(kind==='memory'){key(44,'+ Add','+');key(51,'! Log','!');key(58,'~','~')}
  if(kind==='instructions')key(45,'! Combined','!')
 }else if(page==='usage'){
  frame(role?role+'  /  Context':'F6  Guidance',who,sky);
  put(6,7,'Source',dim);put(29,7,'Available',dim);put(43,7,'In use',dim);end(7,'Est. tokens');
  let total=0;
  kbKinds.forEach((k,i)=>{const y=i+9;put(6,y,(i+1)+'  '+kbTitle(k),sky,1,null,String(i+1));put(32,y,String(plan[k].length),fg);put(45,y,String(plan[k].filter(x=>x.used).length),mint);end(y,cost(plan.used[k]),fg);total+=plan.used[k]});
  put(6,13,'Guidance total',mint,1);end(13,cost(total),mint);
  note(plan.warnings[0]||'MCP usage is separate. Estimates use four characters per token.',plan.warnings.length?amber:dim);
  if(role)key(5,'P Propose memory','p');else{put(5,16,'1–3 Inspect',mint,1);key(23,'B Budgets','b')}
 }else if(page==='scope'||page==='disable'){
  frame(page==='scope'?'Remember this?':a.disabled||a.state==='Disabled'?'Enable skill?':'Disable skill?',who,purple);
  put(5,7,clip(flatText(page==='scope'?a.text:a.name),65),fg,1);
  kbScope.forEach((n,i)=>{line(9+i,p.pick===i,'kbRow:'+i);put(7,9+i,n,i===p.pick?sky:fg,1);put(31,9+i,[s.identity+' in '+v.root,'My agents in '+v.root,'All my repositories and agents','Until this session ends'][i],dim)});
  note('No project file changes. Review before sharing more broadly.');
  key(5,'Enter Save','Enter',mint);if(page==='scope')key(21,'E Edit','e');
 }else if(page==='edit'){
  frame('Edit '+kbTitle(a.kind),a.path||'Local draft',sky);
  const d=p.doc,l=draftLayout(d,63),top=Math.max(0,l.line-7);
  l.rows.slice(top,top+8).forEach((r,i)=>{put(5,6+i,r.text,fg);if(top+i===l.line)put(5+l.x,6+i,r.text[l.x]||' ',base,0,mint)});
  note('Workshop copy · No real project files are edited.',dim);
  key(5,a.kind==='memory'?'Enter Review':'Ctrl+X Review','kbSave',mint)
 }else if(page==='detail'){
  frame(clip(a.name,32),kbTitle(a.kind)+' · '+a.state,sky);
  put(5,6,clip(a.path||scope(a),45),sky);end(6,cost(a.tokens));
  put(5,8,clip(flatText(a.text),65),fg,1);
  if(a.kind==='memory'){
   row(10,'Origin',a.origin||'Workshop sample');row(11,'Saved',(a.actor||'Sample')+' · '+(a.date||'Earlier'));row(12,'Last used',a.last||v.kbLast?.[a.id]||'Not recorded');
   key(19,'E Edit','e');key(29,'Del Forget','Delete',amber);key(42,'S Share…','s',purple)
  }else if(a.kind==='skills'){
   row(10,'Invoke','/skill '+a.id);row(11,'Trust',a.trusted?'Reviewed · No extra permissions':'Review required');row(12,'Lifetime','Current task');
   key(19,'U Use','u');key(27,a.state==='Disabled'?'D Enable':'D Disable','d',amber);key(39,'F Files','f')
  }else{
   row(10,'Order','Personal → project → directory');row(11,'Authority','Cannot expand tool or sandbox permissions');
   key(19,'E Edit','e');if(a.legacy)key(30,'A Adopt','a',purple)
  }
  note(a.reason||'Available when relevant. Advisory only.');key(5,'Enter File','Enter',mint)
 }else{
  const names={audit:'Change log',diff:'Review changes',file:a?.path||'Memory',trust:'Trust this skill?',delete:'Forget this memory?',merged:'Combined instructions',support:'Supporting files'};
  frame(clip(names[page]||label,46),who,sky);
  kbLines(s).slice(p.scroll,p.scroll+8).forEach((l,i)=>put(5,6+i,l,l.startsWith('+')?mint:l.startsWith('−')?red:fg));
  note(page==='delete'?'Removes this entry. Existing transcripts stay intact.':page==='trust'?(v.kbUpdate?'+ Verify CRLF line endings.':'Review the source. No permission changes.'):page==='diff'?'Only the local workshop copy will change.':plan.warnings[0]||'↑ ↓ Scroll',dim);
  if(['diff','trust','delete'].includes(page))key(5,page==='delete'?'Y Forget':page==='trust'?'Y Trust & use':'Y Apply','y',amber)
 }
 if(p.msg)note(p.msg,amber);
 end(16,'Esc Back',dim,'Escape')
}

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

// Workshop only. All identities and authentication outcomes are fixtures.
const obQR=["                                 ", "                                 ", "    █▀▀▀▀▀█ ▄▄▀█▄███  █▀▀▀▀▀█    ", "    █ ███ █ ▀▄ ▄▀ ▄ ▀ █ ███ █    ", "    █ ▀▀▀ █ █▀▄▀▄▀ █▀ █ ▀▀▀ █    ", "    ▀▀▀▀▀▀▀ █ █▄▀ ▀ ▀ ▀▀▀▀▀▀▀    ", "    ▀▀▄█▄▄▀█▄▄  ██▀▀▀ █▀▀ ▀▀▄    ", "    ▀▄█▀  ▀▀▄▄▄▄██▀▄█   █  ▀▀    ", "    ▀ ▀ █▄▀▄▀▄▀ ▄█  ▀██▄ █▄▀█    ", "    ▀▄▄▀▄ ▀▄▄█▄█▄▄▀▄█▀▀▀█ ▀▄▀    ", "    ▀▀ ▀▀▀▀▀█▄▄▄█ ▄██▀▀▀██▀ ▄    ", "    █▀▀▀▀▀█ ▀▄█▄█ █▀█ ▀ ██▄██    ", "    █ ███ █ ▄▄ ▀██▀▄▀▀▀███▄      ", "    █ ▀▀▀ █ ▄▄█▄▄█▄ ▄▄▄▀▀▄▀ ▀    ", "    ▀▀▀▀▀▀▀ ▀▀▀▀▀▀▀▀▀▀▀▀   ▀▀    ", "                                 ", "                                 "];
const obCommands={login:'Connect an account',logout:'Disconnect an account',accounts:'Accounts',trust:'Repository trust',doctor:'Run diagnostics',privacy:'Privacy',welcome:'Getting started'};
const obProviders=['Google','Anthropic','OpenAI','Local models','Other providers'];
const obDefault=[0,4,2,7,8];
const obAddress=['j•••@example.com','d•••@example.com','w•••@example.com','Desktop','Atlas'];
const obPrompts=s=>s.restricted?['Explain restricted mode.','Help me review a file I select.','Show me how to configure permissions.']:s.onboard?.empty?['Help me start a new project.','Create a command-line app.','Plan before writing code.']:samples;
function obRegister(){
 argumentProviders.login={label:'Connect account',verb:'Review',suggest:(s,q)=>obProviders.map((name,i)=>({name,value:i,note:i===3?'On-device inference':i===4?'Compatible endpoint':'Review sign-in methods'})),run:(s,a)=>obOpen(s,'methods',a.value)};
}
function obState(s){
 return s.onboard??={accounts:s.provider?[{provider:0,id:0,label:'Personal',billing:'Subscription',source:'System store',address:obAddress[0]}]:[],active:0,trust:'Repository',filter:'',tips:true}
}
function obSave(s){
 const a=obState(s),account=a.accounts[a.active];
 if(!s.store||a.scenario)return;
 const save={tips:a.tips,seen:a.seen||[],trusted:a.trust==='Repository'&&!s.restricted,account:account&&account.source!=='Session only'?account:null};
 try{s.store.setItem('zrig-setup-v24-'+s.identity,JSON.stringify(save))}catch{s.notice='Setup is temporary · Storage unavailable'}
}
function obLoad(s){
 try{const x=JSON.parse(s.store?.getItem('zrig-setup-v24-'+s.identity)||'null');if(!x)return;
 const a=obState(s);a.seen=x.seen||[];a.tips=x.tips!==false;
 if(x.account&&options[x.account.id]&&obProviders[x.account.provider]){
  a.accounts=[x.account];a.chatOnly=x.account.id===6;s.provider=registered(s,x.account.id);current(s).override=x.account.id;s.global=x.account.id;
  if(x.account.billing==='API billing')a.needsBudget=true
 }else{a.accounts=[];s.provider=null;s.focus=0}
 if(x.account?.id===7||x.account?.id===6||x.account?.id===9)quickPref(s,'routing.profile','Offline');if(x.account?.id===8)quickPref(s,'routing.profile','Private');
 if(!x.trusted){a.trust='Not trusted';s.gate='ask'}
 }catch{}
}
function obPanel(s,page,extra={}){s.overlay='setup';s.mode='chat';s.ob={page,i:0,...extra}}
function obOpen(s,page,id){
 const a=obState(s);
 if(page==='logout'&&a.accounts.length)obPanel(s,'disconnect',{index:a.active});
 else if(page==='methods'&&id>=3)obPanel(s,id===3?'local':'server',{id});
 else obPanel(s,page==='logout'?'accounts':page,{id})
}
function obConnected(s,id,source='System store',model=obDefault[id],label='Personal',billing=id===3?'Device':id===4?'Private':'Subscription'){
 const a=obState(s),v=current(s),account={provider:id,id:model,source,label,billing,address:obAddress[id]};
 if(a.shared)a.expired=false;
 if(billing!=='API billing'){a.needsBudget=false;a.sessionCap=0;rtState(v).paid=false}
 const match=a.accounts.findIndex(x=>x.provider===id&&x.label===label);
 if(match<0)a.accounts.push(account);else a.accounts[match]=account;
 a.active=match<0?a.accounts.length-1:match;if(label==='Development'&&billing==='Subscription')account.address='team@example.invalid';a.expired=false;a.pending=null;a.filter='';a.chatOnly=model===6;
 s.provider=registered(s,model);s.provider.account=label;s.provider.plan=billing;
 v.override=model;s.global=model;s.setup=-1;s.focus=-1;s.mode='chat';s.overlay='';s.confirm=false;
 if(id!==3&&id!==4&&a.localProfile){quickPref(s,'routing.profile',a.localProfile);delete a.localProfile}
 if((id===3||id===4)&&!a.localProfile)a.localProfile=rtProfile(v);
 if(id===3)quickPref(s,'routing.profile','Offline');
 if(id===4){rtState(v).allowed.push(5);quickPref(s,'routing.profile','Private')}
 s.notice='✓ Connected · '+account.address+' · '+billing;obSave(s)
}
function obTrust(s,mode){
 const a=obState(s);a.trust=mode;s.restricted=mode==='Restricted';s.gate='open';s.trustHelp=false;s.hint=false;s.overlay='';s.focus=s.provider?-1:0;
 prefsIO(s).trusted=!s.restricted&&!a.scenario;initPrefs(s);initConversation(s,current(s),true);
 if(s.restricted)s.notice='Restricted · Conversation only · /trust to review';
 obSave(s)
}
function obPick(s,i){
 const a=obState(s);
 if(i===0&&s.detected&&a.scenario!=='ssh'){obConnected(s,0);return}
 if(i===2&&s.detected){obPanel(s,'billing',{id:2,source:'Environment',scope:0});return}
 obOpen(s,'methods',i)
}
function obChoices(s){
 const a=obState(s),ids=a.offline?[3,4]:s.detected?[0,2,1,3,4]:[1,0,2,3,4];
 return ids.filter(i=>obProviders[i].toLowerCase().includes(a.filter.toLowerCase()))
}
function obPickDraw(s,top,{put,band,right}){
 const a=obState(s),ids=obChoices(s);
 put(2,top,'Choose a provider',fg,1);right(top,a.filter?'Filter · '+a.filter:a.offline?'Offline':s.detected?'2 detected':'Welcome to zrig',sky);
 ids.forEach((id,i)=>{
  const y=top+1+i,on=i===s.focus,key='provider:'+i,known=s.detected&&(id===0||id===2);
  band(y,2,72,on?sea:base,key);put(3,y,on?'❯':' ',sky,1);put(6,y,known?'◆':'+',known?mint:dim);
  put(9,y,obProviders[id],on?sky:fg,on);
  put(28,y,known?id===0?obAddress[0]:'Environment':id===3?'On this machine':id===4?'Private server':'Connect account',dim);
  right(y,known?id===0?'Subscription':'API billing':id===3?'Device':id===4?'Configure':'Sign in',id===2?amber:known?mint:purple,0,null,key,71)
 });
 if(!ids.length)put(4,top+2,'No match · Esc clears the filter',amber);
 put(3,top+6,'Type to filter    Enter Choose    Esc Draft    / Commands',dim)
}
function obTick(s){
 const a=s.onboard;if(!a?.pending)return;
 const t=a.pending;if(t.paused||s.overlay!=='setup'||s.ob.page!=='waiting')return;
 if(--t.ticks<=0){a.pending=null;if(t.fail)obPanel(s,'failure',{id:t.id,error:t.fail});else if(t.fast)obPanel(s,'identity',{id:t.id,source:t.source});else obConnected(s,t.id,a.noStore?'Session only':'System store')}
}
function obWait(s,id,device=false){
 const a=obState(s);a.pending={id,device,source:device?'Device authorisation':'Browser authorisation',ticks:device?96:40,fail:a.failure};delete a.failure;
 obPanel(s,'waiting',{id,device})
}
function obAccount(s,idx){
 const a=obState(s),x=a.accounts[idx];
 if(!x)return;
 if(x.billing==='API billing'){obPanel(s,'billing',{id:x.provider,source:x.source,scope:0});return}
 obConnected(s,x.provider,x.source,x.id,x.label,x.billing)
}
function obView(s){
 const a=obState(s),p=s.ob,v=current(s),id=p.id,who=obProviders[id]||'zrig',acct=a.accounts[p.index??a.active],t=a.pending;
 let title=obCommands[p.page]||'Setup',sub='Workshop',rows=[],body=[],foot='Enter Choose   Esc Back',note='';
 switch(p.page){
 case 'login':rows=obProviders.map((x,i)=>[x,['Account or API','Account or API','API billing','No cloud account','Private endpoint'][i]]);break;
 case 'methods':
  title='Connect '+who;sub='Simulated access';
  rows=id===2?[['Sample API key','Metered'],['Environment reference','Metered']]:[['Browser sign-in','Subscription'],['Device authorisation','Subscription'],['Sample API key','Metered'],['Environment reference','Metered']];
  if(a.remote&&id!==2)rows.unshift(rows.splice(1,1)[0]);
  note='Review the account and billing before sending any request.';break;
 case 'browser':title='Sign in with '+who;body=['Use your '+who+' account to authorise zrig.','Access     Model requests and account availability','Billing    Subscription · eligibility simulated','','No browser will open. No credentials are required.'];foot='Enter Simulate sign-in   Esc Back';break;
 case 'waiting':
  title='Connect '+who;sub='Waiting · '+Math.ceil((t?.ticks||0)/8)+'s';
  body=p.device?['Complete sign-in on another device.','','Verification     example.invalid/device','Sample code      RIG-TEST','','Only sample data is shown.']:['Complete sign-in in your browser.','','Browser          Simulated authorisation','Account          '+obAddress[id],'Fallback         example.invalid/authorise','','You can cancel without losing your draft.'];
  foot=p.device?'Q QR code   Enter Complete   X Expire   Esc Cancel':'Enter Complete   R Retry   D Deny   X Expire   Esc Cancel';break;
 case 'identity':
  title='Confirm account';sub=who;body=['Signed in as     '+(p.work?'team@example.invalid':obAddress[id]),'Account          '+(p.work?'Development':'Personal'),'Access           Subscription · simulated','Default model    '+rtModels[obDefault[id]],'Storage          '+(p.storage||(a.noStore?'Session only':'System store · simulated')),'','You can change models later with F7.'];foot='Enter Use account   A Other account   S Storage   Esc Back';break;
 case 'secret':
  title='API credentials';sub=who;body=['Sample credential only · Do not paste a real key.','','API key      '+(p.sample?'•••• •••• •••• 4821':'[ Use generated sample ]'),'Storage      '+(p.storage||(a.noStore?'Session only':'System store · simulated')),'','Typing and clipboard input are disabled here.','No key is retained in drafts, history or exports.'];foot=p.sample?'Enter Review billing   S Storage   Esc Cancel':'Enter Generate sample   Esc Cancel';break;
 case 'storage':
  title='Credential storage';rows=[['Session only','Forget on exit'],['External reference','Managed source']];if(!a.noStore)rows.push(['System store','Native · simulated']);note=a.noStore?'Secure storage unavailable · No plaintext fallback.':'This workshop only records a source label.';break;
 case 'billing':
  title='Review API billing';sub=who;rows=['$1','$5','$20','Custom'].map((x,i)=>[x,i===3?p.amount?'$'+p.amount:'Enter whole dollars':i===p.i?'Proposed limit':'']);note='Metered API · Separate from subscriptions · '+(p.scope?'Session':'Task');foot='← → Scope   Enter Review   Esc Cancel';break;
 case 'cap':
  title='Confirm metered access';sub=who;body=['Source       '+p.source,'Spending cap $'+p.amount+' · '+(p.scope?'Session':'Current task'),'Billing      API usage, separate from a subscription','','Workshop charges are simulated. No test request is sent.','A local estimate cannot guarantee a provider billing limit.'];foot='Y Accept and connect   Esc Back';break;
 case 'amount':title='Custom spending cap';body=['Whole dollars · 1 to 9999','','USD   '+p.text+'▏'];foot='Enter Review   Esc Back';break;
 case 'local':
  title='Local models';sub='Desktop · 36 GB';rows=[['Qwen 8B · MLX','Installed · 32k'],['Apple AFM','Chat only · 8k'],['Coder 7B',rtHost(s).installed[3]?'Installed · 16k':'4 GB download · 6 GB RAM'],['Atlas · private server',a.offline?'Unavailable':'64k · remote']];
  note='Qwen 8B recommended · No external model connection.';break;
 case 'localConfirm':
  title=rtModels[p.model];sub='On device';body=['Effective window    '+rtCaps[p.model]+'k tokens','Runtime             '+rtHardware[p.model-6][5],'Memory              '+rtHardware[p.model-6][2],'Profile             Offline','',''+(p.model===6?'Short text only · Repository tools stay disabled.':'No account needed. Settings remain editable in F7.')];foot='Enter Use model   Esc Back';break;
 case 'server':
  title='Connect private endpoint';sub='Sample configuration';rows=[['Name','Atlas'],['Protocol','OpenAI compatible'],['Endpoint','https://atlas.example.invalid'],['Authentication','Managed reference'],['Model','Qwen 32B · 64k'],['Destination','Private · another machine']];
  note=p.tested?'Simulated connection ready · No data sent.':'Connection test uses sample metadata only.';foot='T Test   Enter Review   Esc Back';break;
 case 'serverReview':title='Approve private destination?';body=['Atlas · sample managed connection','Prompt, selected code and tool output may be included.','Repository and routing restrictions still apply.','','This workshop sends no data.'];foot='Y Connect   Esc Cancel';break;
 case 'accounts':
  title='F7  Accounts';rows=a.accounts.map((x,i)=>[(i===a.active?'✓ ':'  ')+obProviders[x.provider]+' · '+x.label,i===a.active&&a.expired?'Reconnect':x.billing]);
  rows.push(['+ Connect account','Choose a provider']);note=a.managed?'Organisation managed · Address and billing locked':'Account access and billing are managed separately.';foot='Enter Details   A Add   Esc Back';break;
 case 'account':
  title=obProviders[acct.provider]+' · '+acct.label;body=['Identity     '+(p.reveal?'alex@example.invalid':acct.address),'Access       '+acct.billing,'Source       '+acct.source,'Model        '+rtModels[acct.id],'Status       '+(a.expired?'Reconnect required':'Ready'),'Scope        '+s.identity+' · this checkout'];foot='Enter Switch   I Identity   R Reconnect   D Disconnect';break;
 case 'switch':title='Switch account?';body=[obProviders[acct.provider]+' · '+acct.label+' · '+acct.billing,'Your next request may include earlier conversation and code.','Model and destination restrictions still apply.'];foot='Y Switch   Esc Cancel';break;
 case 'disconnect':title='Disconnect account?';body=[obProviders[acct.provider]+' · '+acct.address,'Affected     '+(a.shared?'6 sample agents':'This workshop identity'),'Pending requests may need a different account.','','Disconnect removes the local reference.','Provider-side revocation is separate.'];foot='Y Disconnect   Esc Cancel';break;
 case 'failure':title='Connection needs attention';sub=who;body=[p.error||'Authorisation expired.',a.shared?'6 agents waiting · one reconnect request':'Your session and draft are retained.','',p.details?'Fixture · AUTH_EXPIRED · no credential values':'Reconnect, choose another account or continue locally.'];foot='Enter Retry   A Accounts   L Local   D Details   Esc Back';break;
 case 'trust':title='Repository trust';sub=a.trust;body=[v.root+' · '+v.ref,'Project files    AGENTS.md · .zrig/config.toml','Trust enables eligible project rules and tools.','Provider disclosure and plug-in approvals stay separate.','','Restricted mode keeps project automation disabled.'];foot='Y Trust   T Session   R Restrict   Esc Back';break;
 case 'privacy':rows=[['Analytics','Off'],['Crash upload','Off'],['Background checks',a.quiet?'Off':'Optional · simulated'],['Input history',repository(s).saving?'Local':'Off'],['Draft recovery',prefValue(v,'sessions.drafts')?'Local':'Off'],['Connected services',a.accounts.length+' accounts'],['Contextual hints',a.tips?'Once':'Off']];note='This prototype makes no external provider requests.';foot='Enter Inspect / toggle   H Reset hints   Esc Back';break;
 case 'doctor':title='zrig doctor';sub='Local checks';rows=[['Account',a.expired?'Reconnect':s.provider?'Ready':'Setup needed'],['zcage',a.broken?'Unavailable':s.restricted?'Restricted':'Protected · fixture'],['zexplore',s.restricted?'Disabled':'Available'],['Storage',a.noStore?'Session only':'System store · fixture'],['Repository',a.trust],['Terminal',[apStyle(s).light?'Mist':'Dark',apStyle(s).mode,apGet(s,'glyphs')].join(' / ')],['Local inference','Optional · MLX available']];rows.sort((x,y)=>Number(/needed|Reconnect|Unavailable/.test(y[1]))-Number(/needed|Reconnect|Unavailable/.test(x[1])));foot='Enter Inspect   T Test connection   X Report   Esc Back';break;
 case 'check':title=p.check[0];body=[p.check[1],'Source · '+(p.check[0]==='Terminal'?'Presentation preferences':'Workshop configuration'),'No network requests or changes made.'];foot='Enter Review options   Esc Back';break;
 case 'report':title='Redacted diagnostic preview';body=['zrig · workshop v24','Account        '+(s.provider?'Configured':'Missing'),'Repository     '+a.trust,'Credential IO  '+(a.noStore?'Session only':'Simulated'),'Protection     '+(a.broken?'Unavailable':'Configured'),'','No paths, identity, prompts or credentials included.'];foot='X Export JSON locally   Esc Back';break;
 case 'commands':title='Setup commands';rows=Object.entries(obCommands).filter(([k,n])=>(k+' '+n).toLowerCase().includes(p.q.toLowerCase())).sort((a,b)=>a[1].localeCompare(b[1])).map(([k,n])=>['/'+k,n]);sub='/'+p.q;foot='Type to filter   Enter Open   Esc Back';break;
 case 'welcome':title='Getting started';body=['Type a prompt, then press Enter.','@ references files. / opens commands.','Enter queues while working. Ctrl+Enter steers.','','F3 History     F4 Subagents     F5 Output','F6 Usage       F7 Models        F8 Commands','Use /trust to review repository access.'];foot='L Login   D Doctor   P Privacy   Esc Back';break;
 }
 return {title,sub,rows,body,foot,note}
}
function obDraw(s,{frame,line,put,end,clip}){
 const p=s.ob,{title,sub,rows,body,foot,note}=obView(s);
 if(p.qr){
  frame('Device sign-in','Sample only',sky);
  obQR.forEach((text,i)=>put(5,3+i,text,base,0,fg));
  put(42,8,'Sample verification',sky,1);put(42,10,'example.invalid/device',fg);
  put(42,12,'RIG-TEST',mint,1);put(42,14,'Esc Back',dim);return
 }
 frame(title,sub,['cap','failure','disconnect','trust','billing'].includes(p.page)?amber:sky);
 const offset=Math.max(0,p.i-6);rows.slice(offset,offset+7).forEach(([name,val],j)=>{const i=j+offset,y=j+7,id='ob:'+i;line(y,i===p.i,id);put(7,y,clip(name,31),i===p.i?sky:fg,1,null,id);end(y,clip(val,32),i===p.i?mint:dim,id)});
 body.forEach((x,i)=>put(5,7+i,clip(x,65),i?fg:sky,!i));put(5,14,clip(note,65),dim);put(5,15,clip(p.msg||'',65),amber);put(5,16,clip(foot,66),mint,1)
}
function obKey(s,key){
 const a=obState(s),p=s.ob,v=current(s),k=key.toLowerCase(),ok=key==='Enter',i=p.i,id=p.id,acct=a.accounts[p.index??a.active],view=obView(s);
 const push=(page,x={})=>obPanel(s,page,{back:p,...x}),back=()=>{if(p.back)s.ob=p.back;else s.overlay=''};
 if(k==='escape'){if(p.qr){p.qr=false;a.pending.paused=false;return}a.pending=null;back();return}
 if(key.startsWith('paste:')||key.startsWith('write:'))return;
 if(key.startsWith('ob:')){p.i=+key.slice(3);return}
 if(k==='arrowup'||k==='arrowdown'){p.i=(i+(k==='arrowdown'?1:-1)+view.rows.length)%(view.rows.length||1);return}
 p.msg='';
 switch(p.page){
 case 'commands':
  if(ok&&p.q.startsWith('login ')){const n=obProviders.findIndex(x=>x.toLowerCase().startsWith(p.q.slice(6)));if(n>=0)obOpen(s,'methods',n);else p.msg='Unknown provider';return}
  if(ok&&view.rows[i])obOpen(s,view.rows[i][0].slice(1));else if(k==='backspace'||/^[a-z ]$/.test(k)){p.q=k==='backspace'?p.q.slice(0,-1):(p.q+k).slice(0,16);p.i=0}break;
 case 'login':if(ok)obOpen(s,'methods',i);break;
 case 'methods':
  if(ok){const method=view.rows[i][0];if(method.startsWith('Browser'))push('browser',{id});else if(method.startsWith('Device'))obWait(s,id,true);else if(method.startsWith('Sample'))push('secret',{id});else push('billing',{id,scope:0,source:'Environment'})}break;
 case 'browser':if(ok)obWait(s,id);break;
 case 'waiting':
  if(k==='q'&&p.device&&a.pending){p.qr=!p.qr;a.pending.paused=p.qr;return}
  if(ok&&a.pending){a.pending.fast=true;a.pending.ticks=1;obTick(s)}
  if(k==='r')obWait(s,id,p.device);
  if(['x','d'].includes(k)){a.pending=null;obPanel(s,'failure',{id,error:k==='x'?'Authorisation expired.':'Access was declined.'})}break;
 case 'identity':
  if(k==='a')p.work=!p.work;if(k==='s')push('storage');
  if(ok)obConnected(s,id,p.storage||(a.noStore?'Session only':'System store'),obDefault[id],p.work?'Development':'Personal');break;
 case 'storage':if(ok){p.back.storage=view.rows[i][0];back()}break;
 case 'secret':
  if(k==='s')push('storage');
  if(ok){if(p.sample)push('billing',{id,source:p.storage||(a.noStore?'Session only':'System store'),scope:0});else p.sample=true}break;
 case 'billing':
  if(['arrowleft','arrowright'].includes(k))p.scope=1-p.scope;
  if(ok){if(i===3)push('amount',{text:'',id});else push('cap',{id,source:p.source,amount:[1,5,20][i],scope:p.scope})}break;
 case 'amount':
  if(/^\d$/.test(k))p.text=(p.text+k).slice(0,4);
  if(k==='backspace')p.text=p.text.slice(0,-1);
  if(ok&&+p.text)push('cap',{id,amount:+p.text,scope:p.back.scope,source:p.back.source});break;
 case 'cap':
  if(k==='y'){const r=rtState(v);r.paid=true;rtBudget(v).limit=p.amount*100;a.needsBudget=false;a.sessionCap=p.scope?p.amount*100:0;
   obConnected(s,id,p.source,obDefault[id],'Development','API billing')}break;
 case 'local':
  if(ok){if(i===3){if(a.offline)p.msg='Private endpoint unavailable while offline';else push('server');break}
   if(i===2&&!rtHost(s).installed[3]){if(a.offline)p.msg='A download requires a connection.';else rtPanel(s,'model',{id:9});break}
   push('localConfirm',{model:[7,6,9][i]})}break;
 case 'localConfirm':if(ok)obConnected(s,3,'On device',p.model,'Desktop');break;
 case 'server':
  if(a.offline){p.msg='Unavailable while offline';break}
  if(k==='t')p.tested=true;if(ok)push('serverReview');break;
 case 'serverReview':if(k==='y')obConnected(s,4,'Managed reference',8,'Atlas');break;
 case 'accounts':
  if(a.managed&&(k==='a'||ok&&i===a.accounts.length)){p.msg='Managed by organisation policy';break}if(k==='a'||ok&&i===a.accounts.length)push('login');else if(ok)push('account',{index:i});break;
 case 'account':
  if(k==='i')p.reveal=!p.reveal;
  if(k==='d')push('disconnect',{index:p.index});
  if(k==='r')obOpen(s,'methods',acct.provider);
  if(ok)push('switch',{index:p.index});break;
 case 'switch':if(k==='y')obAccount(s,p.index);break;
 case 'disconnect':
  if(a.managed){p.msg='Managed by organisation policy';return}
  if(k==='y'){
   a.accounts.splice(p.index,1);if(p.index===a.active){s.provider=null;s.focus=0;a.active=-1;a.expired=true;rtState(v).paid=false;rtState(v).allowed=[]}else if(p.index<a.active)a.active--;
   s.overlay='';s.notice='Disconnected · /login to reconnect';obSave(s)
  }break;
 case 'failure':
  if(k==='d')p.details=!p.details;if(ok)obOpen(s,'methods',id??0);if(k==='a')obOpen(s,'accounts');if(k==='l')obOpen(s,'local');break;
 case 'trust':if(['y','r','t'].includes(k))obTrust(s,k==='y'?'Repository':k==='t'?'Session':'Restricted');break;
 case 'privacy':
  if(k==='h'){a.seen=[];a.tips=true;p.msg='Hints reset'}
  if(ok){if(i<2)p.msg='Disabled in this workshop';if(i===2)a.quiet=!a.quiet;if(i===5)push('accounts');if(i===6)a.tips=!a.tips;if(i===3||i===4){if(s.provider&&!s.restricted)openSettings(s,i===3?'sessions.history':'sessions.drafts');else p.msg='Configure after setup.'}}obSave(s);break;
 case 'doctor':if(k==='x')push('report');if(ok)push('check',{check:view.rows[i]});if(k==='t')p.msg=a.offline?'Offline · Local models available':'Simulated connection test passed · No charge';break;
 case 'check':if(ok){const x=p.check[0];if(x==='zcage'&&a.broken){a.broken=false;p.msg='Simulated protection restored'}else if(x==='Terminal'){s.graphics=false;p.msg='ASCII enabled'}else obOpen(s,x==='Account'?'accounts':x==='Local inference'?'local':x==='Storage'?'privacy':'trust')}break;
 case 'report':if(k==='x')try{prefsIO(s).export('zrig-doctor-'+Date.now()+'.json',JSON.stringify(view.body));p.msg='Redacted report exported'}catch{p.msg='Export unavailable'}break;
 case 'welcome':if(['l','d','p'].includes(k))push(({l:'login',d:'doctor',p:'privacy'})[k]);break
 }
}
function obScenario(s,x){
 const a=obState(s);a.scenario=x;a.remote=x==='ssh';a.noStore=x==='storage';a.offline=x==='offline';a.empty=x==='empty';a.shared=x==='agents';a.broken=x==='broken';
 if(x==='restricted'){obTrust(s,'Restricted');return}
 if(x==='existing')return;
 obTrust(s,'Session');s.notice='';
 if(x==='multiple'){obConnected(s,0);obConnected(s,1,'System store',4,'Development');obOpen(s,'accounts')}
 if(['expired','agents','wrong','limit','broken','managed'].includes(x)){
  obConnected(s,0);a.expired=['expired','agents'].includes(x);if(x==='limit')s.limited=0;
  if(x==='broken')obOpen(s,'doctor');else if(x==='managed'){a.managed=true;obOpen(s,'accounts')}
  else if(x==='wrong')obPanel(s,'identity',{id:0});else obPanel(s,'failure',{id:0,error:x==='limit'?'Allowance exhausted · Review another connection.':'Authorisation expired.'})
 }
 if(x==='browser')obPanel(s,'browser',{id:0});
 if(x==='ssh')obWait(s,0,true);
 if(x==='api'||x==='storage')obPanel(s,'secret',{id:2});
 if(x==='local'||x==='offline')obOpen(s,'local');
 if(x==='spark')obOpen(s,'server');
 if(x==='empty')obConnected(s,0)
}

// Shared workshop format. Simulated records only. No filesystem access.
const pfSafe=x=>kbSecret(String(x))?'[redacted]':flatText(String(x)).slice(0,140);
const pfCSV='src/report/csv.rs';
const pfPatch=['@@ 68  write_record','  69   for row in rows {','  70       let field = &row.name;','− 71       writer.write(field)?;','+ 71       let escaped = quote_csv(field);','+ 72       writer.write(&escaped)?;','  73   }'];
function pfNew(v,t){
 return {schema:'zestful.evidence/1',simulation:true,ref:'zrig://session/'+(v.pfIdentity||'local')+'-'+v.id+'/task/'+t.id,task:t.id,objective:pfSafe(t.name||v.title),outcome:'Unrecorded',check:'Unverified',coverage:'Unknown',sandbox:'Unknown',events:[],files:[],effects:[],children:[],points:[],issues:[],cents:null,tokens:null,version:0}
}
function pfLog(r,type,name,result,more={}){
 const id=r.events.length+1;
 const e={id,ref:r.ref+'/event/'+id,time:new Date(r.fixtureTime==null?Date.now():r.fixtureTime+id*3000).toISOString(),actor:'Main',type,name:pfSafe(name),result:pfSafe(result),...more};
 r.events.push(e);return e
}
function pfPoint(r,label){
 const id=r.points.length+1;
 const e=pfLog(r,'Recovery',label,'Snapshot '+id);
 r.points.unshift({id,label:e.name,version:r.version,files:r.files.slice(),event:e.id,time:e.time})
}
function pfEdit(r){
 if(r.files.length)return;
 pfPoint(r,'Before first edit');r.version++;
 const e=pfLog(r,'Mutation',pfCSV,'+2 −1');
 r.files=[{path:pfCSV,patch:pfPatch,event:e.id,actor:e.actor,time:e.time,baseline:'Task start · existing edits preserved'}]
}
function pfObserve(v,e){
 const r=v.proofs?.[v.cx?.id];if(!r||r.expired)return;
 r.sandbox=e.sandbox;
 pfLog(r,'Policy',e.action+' · '+e.resource,e.result,{actor:pfSafe(e.actor),policy:pfSafe(e.policy),reason:pfSafe(e.reason),mode:e.mode,sandbox:e.sandbox,time:e.time,via:e.via});
 if(e.result==='Denied')r.issues.push('Denied · '+pfSafe(e.resource))
}
function pfStart(s,v,t){
 v.pfIdentity=s.identity;const j=v.job;j.taskId=t.id;const r=(v.proofs??={})[t.id]??=pfNew(v,t);
 r.sandbox=cageLevels[cageStatus(v)];r.coverage='Workshop tools';r.outcome='Running';r.start=Date.now();r.check='Unverified';r.cents=(r.cents||0)+1;
 pfLog(r,'Task',r.objective,'Running',{actor:pfSafe(s.identity),sandbox:r.sandbox,mode:permissions[v.permission||0]});
 pfLog(r,'Routing',j.routed||options[choice(s)].name,rtProfile(v),{cents:1})
}
function pfFinish(s,v,j){
 const r=v.proofs?.[j.taskId];if(!r)return;
 r.seconds=(r.seconds||0)+Math.round(j.clock/8);delete r.start;
 r.outcome=j.state==='stopped'?'Stopped':/denied|blocked/i.test(j.final)?'Blocked':'Completed';
 if(r.outcome!=='Stopped')r.cents+=7;
 if(j.clock>=36&&r.outcome==='Completed'){
  r.check=s.halts[0]?'Unverified':j.fail?'Failed':'Checks passed';
  pfLog(r,'Verification','Export suite',s.halts[0]?'Stopped':j.fail?'23 passed · 1 failed':'24 passed',{actor:'Tester',source:'Existing tests',version:r.version});
  if(j.fail)r.issues.push('Test failed · csv_quoted_name')
 }
 pfLog(r,'Outcome',r.outcome,r.check,{cents:r.outcome==='Stopped'?0:7});
 if(r.files.length)pfPoint(r,'Turn '+j.turn+' complete')
}
function pfFixture(v,n){
 const i=Number(n),r=pfNew(v,{id:1,name:'Fix quoting in CSV exports'});
 Object.assign(r,{scenario:i,fixtureTime:Date.now()-94000,coverage:'Workshop tools',sandbox:i===6?'Unrestricted':'Enforced',outcome:'Completed',check:'Checks passed',seconds:94,cents:18,tokens:8400,limit:50});
 pfLog(r,'Task',r.objective,'Started',{sandbox:r.sandbox,authority:'Project policy',agent:'rig-build'});
 pfLog(r,'Routing','Gemini · implementation','Project default',{fallback:false});
 pfLog(r,'Explore','zexplore refs write_record','46 matches');
 pfLog(r,'Policy','Read · '+pfCSV,'Allowed',{policy:'Repository read'});
 if(i===1){delete r.fixtureTime;Object.assign(r,{step:0,outcome:'Running',check:'Unverified',seconds:0,cents:1,tokens:350});return r}
 if(i===5){
  pfLog(r,'Policy','Network · registry','Denied',{policy:'Network off',reason:'Dependency unavailable'});
  r.outcome='Blocked';r.check='Unverified';r.issues.push('Dependency fetch denied');r.cents=2
 }else{
  pfLog(r,'Policy','Edit · '+pfCSV,'Allowed',{policy:'Project · workspace write'});pfLog(r,'Dispatch','Edit · '+pfCSV,'Started');pfEdit(r);
  if(i===3){pfLog(r,'Verification','csv_quoted_name','Failed',{cents:4});pfLog(r,'Repair','Correct quoting order','Retry 1 of 2',{cents:3});r.version++}
  if(i===4||i===9){
   for(const [actor,result,cents] of [['Tester','24 passed',3],['Reviewer',i===4?'Rejected · missing CRLF case':'Accepted',5]]){
    const e=pfLog(r,'Delegation',actor,result,{actor,cents,authority:'Read only',limit:8});
    r.children.push({actor,result,cents,event:e.id,ref:e.ref,authority:e.authority,limit:e.limit})
   }
   r.check=i===4?'Failed':'Acceptance verified';if(i===4)r.issues.push('Review rejected · CRLF case missing')
  }
  if(i===7||i===8){
   for(let k=1;k<=5;k++)pfLog(r,'Retry','cargo test csv_quoted_name','Failed',{attempt:k,cents:5});
   r.outcome=i===7?'Budget exhausted':'Stopped';r.cents=i===7?50:30;r.check='Failed';r.issues.push(i===7?'Budget exhausted · 50¢ of 50¢':'5 identical failures · retry limit')
  }
  if(i===10){r.overlap=true;r.issues.push('Overlapping edits · ownership unclear');pfLog(r,'External','Concurrent write',pfCSV)}
  if(i===11){r.effects=['Pushed fix/export','Opened PR #82'];r.effects.forEach(x=>pfLog(r,'External',x,'Recorded'))}
  if(i===12){r.coverage='Incomplete';r.outcome='Partial';r.issues.push('Capture interrupted · outcome unknown')}
  if([2,12].includes(i))r.check='Unverified';
  if(i===10)r.check='Stale';
  if(['Checks passed','Acceptance verified'].includes(r.check)||i===4)pfLog(r,'Verification','Export suite','24 passed',{source:'Existing tests',version:r.version});
  if(![10,12].includes(i))pfPoint(r,'Task boundary')
 }
 if(i===13){r.expired=true;r.coverage='Summary only';r.issues.push('Details and snapshots expired');r.events=[];r.files=[];r.points=[]}
 else pfLog(r,'Outcome',r.outcome,r.check);
 delete r.fixtureTime;
 if(i===14)pfRestore(r,r.points.at(-1));
 return r
}
function pfRestore(r,p){
 if(!p||r.overlap||r.expired||r.outcome==='Running'||r.coverage==='Incomplete'||!r.points.includes(p))return false;
 pfPoint(r,'Before restoration');r.files=p.files.slice();r.version=p.version;r.check='Stale';
 pfLog(r,'Recovery','Restored snapshot '+p.id,'Checks stale',{actor:'Operator',reason:'Selected recovery point',remaining:r.effects.slice(),files:r.files.map(x=>x.path)});return true
}
function pfTick(s){
 if(!s.pfLive)return;s.pfLive=false;
 for(const v of s.list)for(const r of Object.values(v.proofs||{})){
  if(r.step==null)continue;
  s.pfLive=true;if(++r.step%8)continue;
  r.seconds++;r.cents++;r.tokens+=410;
  if(r.step===24){pfLog(r,'Dispatch','Edit · '+pfCSV,'Started');pfEdit(r)}
  if(r.step===56)pfLog(r,'Verification','Export suite','Running');
  if(r.step===120){r.outcome='Completed';r.check='Checks passed';pfLog(r,'Verification','Export suite','24 passed',{version:r.version});pfPoint(r,'Task boundary');pfLog(r,'Outcome',r.outcome,r.check);delete r.step}
 }
}
function pfRead(r,level='summary',after=0,filter={}){
 const {schema,simulation,ref,outcome,check,issues,coverage}=r;
 const out={schema,simulation,ref,outcome,check,issues,coverage,cursor:r.events.length,status:rigStatus(r)};
 if(level==='status')return out;
 Object.assign(out,{objective:r.objective,sandbox:r.sandbox,cents:r.cents,tokens:r.tokens,seconds:r.seconds,files:r.expired?null:r.files.length,effects:r.effects,checkpoints:r.points.length});
 if(r.execution)out.execution=r.execution;
 if(level==='summary')return out;
 const rows=r.events.filter(e=>e.id>after&&Object.entries(filter).every(([k,val])=>e[k]===val));
 out.events=level==='detail'?rows.slice(0,10):rows;
 out.cursor=out.events.at(-1)?.id??after;
 if(level==='full')Object.assign(out,{artifacts:r.files,children:r.children,snapshots:r.points.map(({files,...p})=>({...p,paths:files.map(f=>f.path)}))});
 return out
}
function pfConsistent(r){
 return r.events.length>0&&r.events.every((e,i)=>e.id===i+1&&e.ref===r.ref+'/event/'+e.id)&&[...r.files,...r.points,...r.children].every(x=>Number.isInteger(x.event)&&!!r.events[x.event-1])
}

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

// In-process workshop authority. A single serial owner linearizes allocations.
// No remote leases, durable journal or crash recovery are implied.
function allocationOwner(ceiling){
 if(!Number.isSafeInteger(ceiling)||ceiling<0)throw RangeError('Invalid ceiling');
 const reservations=new Map(),completed=new Map();
 let available=ceiling,spent=0,online=true;
 function reserve(id,amount){
  if(typeof id!=='string'||!id||!Number.isSafeInteger(amount)||amount<0||completed.has(id))return false;
  if(reservations.has(id))return reservations.get(id)===amount;
  if(!online||amount>available)return false;
  reservations.set(id,amount);available-=amount;return true
 }
 function settle(id,actual){
  if(completed.has(id))return completed.get(id)===actual;
  const amount=reservations.get(id);
  if(amount==null||!Number.isSafeInteger(actual)||actual<0||actual>amount)return false;
  reservations.delete(id);completed.set(id,actual);available+=amount-actual;spent+=actual;return true
 }
 return {reserve,settle,connected:value=>{online=!!value},snapshot:()=>({ceiling,available,spent,reserved:ceiling-spent-available,online})}
}

const lcBench={
  "mode": "Known-patch replay · estimated four-byte units · no model",
  "prices": {
    "cacheRead": 0.2,
    "cacheWrite": 2.5,
    "freshInput": 2,
    "output": 8
  },
  "variants": {
    "serial": {
      "tasks": 20,
      "accepted": 20,
      "calls": 120,
      "medianTurns": 6,
      "cacheRead": 0,
      "cacheWrite": 56101,
      "freshInput": 0,
      "output": 512,
      "totalUSD": 0.1443485,
      "usdPerAccepted": 0.00721743,
      "incrementalWritesMatch": false
    },
    "frozen": {
      "tasks": 20,
      "accepted": 20,
      "calls": 120,
      "medianTurns": 6,
      "cacheRead": 38910,
      "cacheWrite": 17191,
      "freshInput": 0,
      "output": 512,
      "totalUSD": 0.0548555,
      "usdPerAccepted": 0.00274278,
      "incrementalWritesMatch": true
    },
    "digest": {
      "tasks": 20,
      "accepted": 20,
      "calls": 120,
      "medianTurns": 6,
      "cacheRead": 21646,
      "cacheWrite": 8300,
      "freshInput": 0,
      "output": 512,
      "totalUSD": 0.0291752,
      "usdPerAccepted": 0.00145876,
      "incrementalWritesMatch": true
    },
    "batched": {
      "tasks": 20,
      "accepted": 20,
      "calls": 80,
      "medianTurns": 4,
      "cacheRead": 11070,
      "cacheWrite": 8220,
      "freshInput": 0,
      "output": 504,
      "totalUSD": 0.026796,
      "usdPerAccepted": 0.0013398,
      "incrementalWritesMatch": true
    }
  }
}
;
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

// Personal presentation. Kept outside the transcript and model inputs.
const apCommands={appearance:'Appearance',accessibility:'Accessibility',theme:'Theme',contrast:'Contrast',motion:'Motion',glyphs:'Glyphs',linear:'Linear view',repeat:'Speak last update',status:'Status summary'};
const apOptions=[
 ['theme','Theme','Auto Light Dark','Auto follows the host. Light uses the Mist palette.'],
 ['contrast','Contrast','Standard High','High adds a reverse selection and stronger boundaries.'],
 ['motion','Motion','Auto Full Reduced Off','Auto follows reduced motion. Reduced and Off hold the scene.'],
 ['glyphs','Glyphs','Auto Enhanced Unicode ASCII','Unicode replaces private icons. ASCII uses simple markers.'],
 ['color','Color','Auto Truecolor 256 16 Mono Plain','Mono keeps emphasis. Plain removes terminal styling.'],
 ['background','Background','Opaque Terminal Auto','Terminal uses the host background for the main surface.'],
 ['linear','Linear view','Off On','Read updates as lines of text without artwork.'],
 ['updates','Updates','Changes Complete','Complete limits automatic announcements to outcomes.'],
 ['alerts','Attention bell','Off On','Ring once when an action is needed in the terminal.'],
 ['notices','Notices','Timed Persistent','Persistent keeps the last notice available until dismissed.'],
 ['weight','Bold text','On Off','Switch off bold if the host remaps it to bright colors.'],
 ...[['period','.'],['comma',',']].map(([id,key])=>[id,'Ctrl+K '+key,'Off Appearance F1 F2 F3 F4 F5 F6 F7 F8 F9 F10','Personal shortcut. The numbered keys always stay available.']),
 ['reset','Reset appearance','Keep Reset','Reset personal display settings only.']
].map(([id,name,opts,help])=>({id,key:'appearance.'+id,name,values:opts.split(' '),help}));
function apRegister(){
 for(const o of apOptions){
  if(!['glyphs','reset'].includes(o.id))pref('Appearance',o.key,o.name,o.values,o.values[0],o.help,'accessibility display','u');
  if(Object.hasOwn(apCommands,o.id))argumentProviders[o.id]={label:o.name,verb:'Apply',suggest:()=>o.values.map(name=>({name,value:name,note:o.help})),run:(s,item)=>apSet(s,o,item.value)}
 }
}
function apGet(s,id){
 if(s.ap?.item.id===id)return s.ap.value;
 return prefValue(current(s),'appearance.'+id)
}
function apOpen(s,id){
 if(id==='repeat'||id==='status'){
  const t=rigStatus(current(s).ex?.record,current(s),s);s.notice=(id==='repeat'&&s.apLast||[t.execution,t.outcome,t.verification,t.attention==='None'?'':t.attention].filter(Boolean).join(' · ')).slice(0,54);s.apRepeat=(s.apRepeat||0)+1;return
 }
 const item=apOptions.find(o=>o.id===id)||apOptions[id==='accessibility'?1:0];
 s.ap={item,value:prefValue(current(s),item.key)??'Keep'}
}
function apSet(s,item,value){
 if(item.id==='reset'){
  if(value==='Reset'){
   const io=prefsIO(s),raw=s.config.docs.user.text;
   let text=raw;
   try{
    for(const d of prefs)if(d.key.startsWith('appearance.')&&!prefLocked(current(s),d.key))text=patchPref(text,s,current(s),d,'user',undefined);
    const doc=readPrefs(text);if(doc.errors.length)throw Error(doc.errors[0]);
    io.write(text,raw);s.config.docs.user=doc;rememberPrefs(s);
    for(const v of s.list)if(v.settings)for(const key in v.settings.user)if(key.startsWith('appearance.')&&!prefLocked(v,key))delete v.settings.user[key];
    setRuntimePrefs(s,current(s),null);s.notice='Appearance reset'
   }catch(e){s.notice=e.message.slice(0,44)}
  }
 }else if(quickPref(s,item.key,value,'user'))s.notice=item.name+' · '+value;
 s.ap=null
}
function apKey(s,k){
 if(k==='appearanceDemo'||(s.prefix||s.apPrefix)&&/^[qQ]$/.test(k)){
  s.prefix=s.apPrefix=false;apOpen(s,'theme');return true
 }
 if(s.apPrefix){s.apPrefix=false;if(k==='Escape')return true}
 if(!s.ap){
  if(k==='prefix'&&(s.gate!=='open'||s.overlay==='setup'||s.restricted)){s.apPrefix=true;return true}
  if(k==='Escape'&&s.notice&&!s.overlay&&!s.confirm&&apGet(s,'notices')==='Persistent'){s.notice='';return true}
  return false
 }
 const a=s.ap,i=apOptions.indexOf(a.item),vs=a.item.values,n=apOptions.length;
 if(k==='Escape')s.ap=null;
 else if(k==='Enter')apSet(s,a.item,a.value);
 else if(['ArrowLeft','ArrowRight',' ','Tab'].includes(k)&&!prefLocked(current(s),a.item.key))a.value=vs[(vs.indexOf(a.value)+(k==='ArrowLeft'?-1:1)+vs.length)%vs.length];
 else if(/^apRow:/.test(k)||['ArrowUp','ArrowDown','Home','End','PageUp','PageDown'].includes(k)){
  const j=k.startsWith('apRow:')?+k.slice(6):k==='Home'?0:k==='End'?n-1:k==='PageUp'?Math.max(0,i-6):k==='PageDown'?Math.min(n-1,i+6):(i+n+(k==='ArrowUp'?-1:1))%n;
  if(j===i&&k.startsWith('apRow:'))return apKey(s,'ArrowRight');
  apOpen(s,apOptions[j].id)
 }
 return true
}
const apNight=palette.slice();
function apStyle(s){
 const theme=apGet(s,'theme'),light=theme==='Light'||theme==='Auto'&&!!s.store?.light;
 const high=apGet(s,'contrast')==='High',color=apGet(s,'color'),mode=color==='Auto'?s.store?.colors||'Truecolor':color;
 const motion=apGet(s,'motion'),glyphs=apGet(s,'glyphs'),linear=apGet(s,'linear')==='On';
 const animate=!s.apSmall&&s.motion!==false&&!linear&&(motion==='Full'||motion==='Auto'&&!s.store?.reduce);
 return {light,high,mode,linear,animate,glyphs,bg:apGet(s,'background'),bold:apGet(s,'weight')!=='Off',mono:['Mono','Plain'].includes(mode)}
}
const apRgb=h=>[1,3,5].map(i=>parseInt(h.slice(i,i+2),16));
function apLum(hex){
 const a=apRgb(hex).map(c=>c<=10?c/3294.6:((c/255+.055)/1.055)**2.4);
 return .2126*a[0]+.7152*a[1]+.0722*a[2]
}
function apRatio(a,b){const x=apLum(a)+.05,y=apLum(b)+.05;return Math.max(x/y,y/x)}
const apMaps=new Map();
function apPalette({light,high,mono}){
 const id=[light,high,mono].join();
 if(apMaps.has(id))return apMaps.get(id);
 const colors=apNight.slice(),fill=(at,str)=>colors.splice(at,str.split(' ').length,...str.split(' ').map(x=>'#'+x));
 if(light){
  fill(0,high?'ffffff 000000 252525 004c33 003268 632600 4a1f72 870020 333333 f0f0f0 e6f2ff e6f4ee ffeecf f3edf9':'f6f7fa 192236 48556b 00654f 00548f 874200 633ba5 b0233d 8291a8 e5ebf4 e1efff def3e8 ffe9ca f0e9fc');
  fill(39,high?'ffffff c5defa 303030':'ffffff d8e9fc 526078');
  for(const [k,j] of [[16,6],[17,6],[18,6],[23,5],[24,5],[25,7],[35,3],[36,4],[37,6],[38,6]])colors[k]=colors[j]
 }else if(high)fill(0,'000000 ffffff d8e1f2 78ffcd 8ceaff ffda8c dbbeff ffa6ac a4b2cc 101524 071c29 091e1c 270f17 181326');
 if(mono)for(let i=0;i<colors.length;i++)colors[i]=([0,9,10,11,12,13,39,40].includes(i)===light)?'#ffffff':'#000000';
 const pairs=new Map();
 function pair(c,h){
  const k=c*100+h;if(pairs.has(k))return pairs.get(k);
  const ratio=high?7:4.5;
  let bg=colors[h],ink=colors[c];
  const target=apLum(bg)>.179?'#000000':'#ffffff';
  if(apRatio(target,bg)<ratio)bg=target==='#ffffff'?'#000000':'#ffffff';
  if(apRatio(ink,bg)<ratio){
   const rgb=apRgb(ink),to=apRgb(target);
   for(let i=1;i<=20;i++){
    ink='#'+rgb.map((x,j)=>Math.round(x+(to[j]-x)*i/20).toString(16).padStart(2,'0')).join('');
    if(apRatio(ink,bg)>=ratio)break
   }
  }
  const index=x=>colors.includes(x)?colors.indexOf(x):colors.push(x)-1;
  const p=[index(ink),index(bg)];pairs.set(k,p);return p
 }
 const map={colors,pair};apMaps.set(id,map);return map
}
function apAscii(ch){
 if(/^[ -~]*$/.test(ch))return ch;
 if(/[─━–—]/.test(ch))return '-';
 if(/[│┃]/.test(ch))return '|';
 if(/[╭╮╰╯┌┐└┘├┤┬┴┼]/.test(ch))return '+';
 return ({'‹':'<','❯':'>','›':'>','→':'>','←':'<','↑':'^','↓':'v','▾':'v','✕':'x','×':'x','✓':'+','✔':'+','●':'*','○':'o','·':'.','…':'.','█':'#','░':'-','◆':'*','◇':'?','’':"'",'“':'"','”':'"'})[ch]||'*'
}
function apGrid(s,grid){
 const a=s.ap,st=apStyle(s),map=apPalette(st);
 s.apPaint=map;
 if(a){
  const offset=grid[0][2][4]==='skyline'||grid[0][2][4]==='asciiSky'?1:0;
  const i=apOptions.indexOf(a.item),top=Math.min(apOptions.length-6,Math.max(0,i-2));
  const line=(y,str,c=fg,bg=night,id='')=>{
   const text='│'+str.slice(0,70).padEnd(70)+'│';
   for(let j=0;j<72;j++)grid[y+offset][j+2]=[text[j],j===0||j===71?sky:c,bg,+(bg===cursorBG),id]
  };
  for(let y=5;y<=17;y++)line(y,'');
  for(const y of [5,17])for(let x=2;x<=73;x++)grid[y+offset][x]=[x===2?y===5?'╭':'╰':x===73?y===5?'╮':'╯':'─',sky,night,0,''];
  line(6,'  Appearance & accessibility'.padEnd(52)+(i+1)+' / '+apOptions.length,sky);
  for(let j=top;j<top+6;j++){
   const o=apOptions[j],on=j===i,v=on?a.value:apGet(s,o.id)??'Keep';
   line(7+j-top,(on?'  ❯ ':'    ')+o.name.padEnd(24)+(on?'‹ ':'  ')+v+(on?' ›':'')+(prefLocked(current(s),o.key)?'   Locked':''),on?sky:fg,on?cursorBG:night,'apRow:'+j)
  }
  line(13,'  '+a.item.help,dim);
  line(14,'  '+(st.light?'Mist':'Dark')+'  ·  '+st.mode+'  ·  '+(st.animate?'Motion on':'Static')+'  ·  Personal',mint);
  line(16,'  ↑ ↓ Select    ← → Preview    Enter Save    Esc Cancel',sky)
 }
 for(const row of grid)for(const cell of row){
  let [ch,c,h,b]=cell;
  if((st.high||st.mono)&&h===cursorBG){c=base;h=fg;b=1}
  if(st.mono){const inverse=c===base||h===fg;c=inverse?base:fg;h=inverse?fg:base}
  if(st.linear||s.apSmall)cell[6]=ch;
  if(st.glyphs==='ASCII')ch=apAscii(ch)+(cell[5]===2?' ':'');
  else if(st.glyphs==='Unicode'&&/[\ue000-\uf8ff]|\p{Co}/u.test(ch))ch='◆';
  if(!st.animate&&/[⠀-⣿]/.test(ch))ch='*';
  [cell[1],cell[2]]=map.pair(c,h);cell[0]=ch;cell[3]=st.bold?b:0
 }
 return grid
}
function apStatus(s){
 const v=current(s);
 if(!s.ap&&s.overlay==='approve')return 'Approval request. '+(['Allow once','Deny','Allow for session'][s.pick]||'No selection');
 if(!s.ap&&s.waiting)return 'Review needed. Tab to inspect.';
 return [s.ap?.item.name,s.ap?.value,s.overlay||s.gate!=='open'&&s.gate||v.status,s.notice].filter(Boolean).join(' · ')||'Ready'
}
function apText(s,grid){
 const lines=[];
 for(const [y,row] of grid.entries()){
  if(['skyline','asciiSky'].includes(row[2]?.[4])||s.ap&&(y<5||y>18))continue;
  let t=row.map(c=>c[6]??c[0]).join('').trim()
   .replace(/^[╭╰│]|[╮╯│]$/g,'').replace(/[─━]+/g,' ')
   .replace(/\p{Co}|[⠀-⣿▁-▟✻◆◇▾▸]/gu,' ').replace(/ +/g,' ').trim()
   .replace(/^❯ /,s.ap||s.overlay&&y<19?'Selected  ':'Prompt  ')
   .replace(/← →/g,'Left/Right').replace(/↑ ↓/g,'Up/Down').replace(/[‹›]/g,'');
  if(s.overlay==='approve'&&!s.ap&&y===16)t=s.details?'Space hides details. Esc returns to draft.':'Space shows details. Esc returns to draft.';
  if(s.ap&&y===18&&!/^[+╰]/.test(t))continue;
  if(!t||/^[+╭╮╰╯\- ]+$/.test(t))continue;
  if(s.overlay==='approve'&&!s.ap&&t.includes('Allow once')&&t.includes('Deny'))t='1 Allow once   2 Deny'+(s.details?'   3 Allow for session':'')+'. '+(s.pick<0?'No selection':'Selected '+(s.pick+1))+'. Enter to confirm.';
  if(apGet(s,'glyphs')==='ASCII')t=[...t].map(apAscii).join('');
  lines.push(t)
 }
 return lines.join('\n')
}

// Public status projection for the workshop. Keep independent of UI focus.
function rigStatus(r={},v={},s={}){
 r??={};
 const phase=r.outcome||v.ex?.phase||v.status||'Ready',check=r.check||'Unverified';
 const activity=['Recovering','Verifying','Waiting'].includes(phase)?phase:phase==='Running'?'Executing':'Idle';
 const execution=['Blocked','Budget exhausted'].includes(phase)?'Blocked':
  ['Stopped','Paused'].includes(phase)?phase:
  ['Completed','Failed','Partial','Accepted'].includes(phase)?'Finished':
  activity!=='Idle'?'Running':'Ready';
 const verification=/^Failed|Rejected/.test(check)?'Failed':check==='Stale'?'Stale':/passed|acceptance verified|independently reviewed/i.test(check)?'Passed':check==='Unavailable'?'Unavailable':execution==='Running'?'Pending':'Unverified';
 const outcome=execution==='Stopped'?'Cancelled':phase==='Partial'?'Partial':execution!=='Finished'?'Pending':
  phase==='Failed'||verification==='Failed'?'Failed':check==='Acceptance verified'&&r.coverage!=='Incomplete'?'Accepted':'Unverified';
 const needs=s.waiting||v.job?.request||(['approve','ask','blocked'].includes(s.overlay)?s.overlay:null);
 const attention=needs==='approve'?'Approval':needs==='ask'?'Question':v.ex?.request||needs==='blocked'||execution==='Blocked'?'Intervention':'None';
 const sandbox=r.sandbox||('cage' in v?cageLevels[cageStatus(v)]:'Unknown');
 return {execution,activity,attention,outcome,verification,protection:({Enforcing:'Enforced',Unrestricted:'Disabled'})[sandbox]||sandbox}
}
function rigExit(status){
 if(status.execution==='Blocked'||status.execution==='Paused')return 3;
 return ({Accepted:0,Failed:1,Cancelled:4,Partial:5,Unverified:6})[status.outcome]??1
}
// Additional named controls use the existing controller, including policy gates.
const operatorActions={
 review:['View pending decision','Inspect without granting access','Tab',s=>s.waiting||current(s).ex?.request||current(s).ext?.pending],
 editqueue:['Queued instruction editor','Move the next instruction into the composer','editQueue',s=>current(s).queue.length],
 runheld:['Start held queue','Dispatch the next held instruction','runHeld',s=>current(s).held&&current(s).queue.length],
 cancelcompact:['Withdraw pending compaction','Keep current context','cancelCompact',s=>current(s).cxPending],
 undotask:['Undo empty task boundary','Restore the previous context','undoBoundary',s=>{const v=current(s);return v.taskAt===v.turns.length&&(v.undo||v.cx&&cxTask(v).prior&&!cxTask(v).turns.length)}],
 savepoint:['Store recovery point','Save the active execution locally','savePoint',s=>current(s).ex?.record],
 continue:['Open last conversation','Continue the previous conversation','continueDemo',s=>s.list.some(v=>v.turns.length)],
 attachments:['View attachments','Inspect or remove draft snapshots','attachments',s=>current(s).files?.length],
 timeline:['View execution activity','Inspect execution events','executionTimeline',s=>current(s).ex?.record],
 copyoutput:['Copy command output','Copy the current command log','copyLog',s=>commandRows(s).length]
};
function operatorRun(s,id,key){
 const [, ,action,available]=operatorActions[id];
 if(!available(s)){s.notice='Unavailable here · '+operatorActions[id][0];return}
 if(action==='savePoint'){const v=current(s);lcSave(s,v,true);s.notice=lcState(v).saved;return}
 if(action==='executionTimeline'){exOpen(s);exSub(s,'Timeline');return}
 if(action==='copyLog'){s.copyLog=commandRows(s)[s.agent]?.lines?.join('\n')||commandRows(s)[0].lines.join('\n');return}
 key(action)
}
function rigCatalog(s){
 return commands({...s,term:'',slash:false}).map(([label,id,shortcut])=>({
  id,command:'/'+slashName(id),label,shortcut:shortcut||null,arguments:argumentProviders[id]?.label||null
 }))
}

// Workshop preferences. Each live conversation keeps its own copy of the
// resolved layers. The journal, grants, prompt data and credentials stay out.
const prefModels=options.map(x=>x.name);
const prefScopes={policy:'Organization',cli:'Command line',session:'This session',agent:'Agent + repo',repo:'Repository',user:'My default',project:'Project file',base:'Built-in'};
const prefOrder=Object.keys(prefScopes),editableScopes=['session','agent','repo','user'];
const prefs=[];
function pref(group,key,name,values,base,help,tags='',scopes='saru',flags=''){
 const allowed=editableScopes.filter(id=>scopes.includes(id[0]));
 prefs.push({group,key,name,values,base,help,tags,allowed,advanced:flags.includes('a'),sensitive:flags.includes('!'),project:flags.includes('p')})
}
const toggleValues=[true,false];
pref('Appearance','appearance.animation','Animation',toggleValues,true,'Animate activity and the shooting star in Pulse.','motion spinner','u');
pref('Appearance','appearance.style','Appearance',['Pulse','Minimal'],'Pulse','Pulse shows the mountain scene. Minimal keeps the prompt quiet.','style theme colors','u');
pref('Appearance','appearance.glyphs','Glyph fallback',['Auto','Enhanced','Unicode','ASCII'],'Auto','Use ASCII mountains on terminals without graphics.','font symbols art','u');
pref('Appearance','appearance.artwork','Startup artwork',toggleValues,true,'Show mountains on the Pulse welcome screen.','intro splash logo','u');
pref('Composer','composer.fold','Fold long pastes',toggleValues,true,'Collapse new pastes over five lines or 500 characters.','paste logs multiline','saru','p');
pref('Composer','composer.enter','Multiline input',['Enter sends','Enter adds line'],'Enter sends','With multiline on, Ctrl+Enter sends. Ctrl+G always steers.','keyboard submit newline','su');
pref('Context','context.attachment_warning','Attachment warning',[1,99999999],4000,'Warn above this many tokens per attachment.','tokens file limit size budget','aru','p');
pref('Context','context.autocompact','Autocompact',['Auto','Ask first','Manual'],'Auto','Choose when older work is summarized to free context.','compact summary tokens window usage f6');
pref('Context','context.warning','Context warning',[50,99],90,'Warn when estimated input reaches this percent of context.','tokens percent usage threshold','saru','p');
pref('Models','models.credentials','Credential reference',[],null,'Provider credentials use the host credential store.','key account token secret','', 'a');
pref('Models','models.fallback','Fallback model',['Off',...prefModels],'Off','Choose a different provider if the primary reaches a limit.','quota backup switch f6','s','!');
pref('Models','models.model','Model',prefModels,prefModels[0],'Choose the primary model for new requests.','provider default f7','saru','!');
pref('Models','models.effort','Reasoning effort',['Model default','Low','Medium','High','Max'],'Model default','Use the model default or select a supported effort.','thinking depth f7');
pref('Output','output.copy','Copy selections',toggleValues,true,'Copy selected terminal text to the clipboard on release.','automatic clipboard mouse','u','!');
pref('Output','output.wrap','Wrap output',toggleValues,true,'Wrap long lines in expanded command output.','logs f5','saru','p');
pref('Permissions','permissions.mode','Edit mode',permissions,'Ask to edit','Review session permissions in Ctrl+O.','approval sandbox auto plan','s','!');
pref('Permissions','permissions.network','Tool network',[],'Blocked','Project policy blocks outbound tool connections.','zcage isolation sandbox rules','');
pref('Plugins','plugins.cargo.enabled','Cargo · Replay',toggleValues,true,'Enable the sample /replay command in the catalogue.','plugin test command','saru','!');
pref('Sessions','sessions.drafts','Draft recovery',toggleValues,true,'Save pending text and attachment snapshots locally.','autosave storage privacy','u','!');
pref('Sessions','sessions.history','Save input history',toggleValues,true,'Save new inputs for this agent in this checkout.','recall prompts privacy','a','!');
pref('Sessions','sessions.start','Startup session',['Home','Continue'],'Home','Open the welcome screen or resume the last session.','restart restore','u');
pref('Sessions','sessions.isolation','Task isolation',cxModes,'Explicit','Give each new task a fresh context window.','tokens fresh memory','saru');
pref('Subagents','subagents.concurrency','Concurrent subagents',[1,2],2,'Run one or both of the two scripted workers at a time.','parallel limit agents','saru');
for(const role of ['Review','Test'])pref('Subagents','subagents.'+role.toLowerCase(),role+' model',['Inherit',...prefModels],role==='Test'?prefModels[1]:prefModels[5],'Route new '+role.toLowerCase()+' work to this model.','delegation worker role','saru','!');
pref('Tools','tools.exclude','Search exclusions',['Ignored files','Ignored + fixtures','Ignored + tests'],'Ignored files','Hide extra paths from @ search in this checkout.','file paths zexplore filter','aru','ap');
pref('Tools','tools.index','zexplore index',toggleValues,true,'Use the index for symbol search. Off uses a path scan.','file search symbols filesystem','saru');
kbRegister();cxRegister();rtRegister();obRegister();pfRegister();exRegister();apRegister();registerExtensions();registerExtCommands();
const commonPrefs=['appearance.style','models.model','models.effort','context.autocompact','context.attachment_warning','sessions.history','sessions.isolation'];
const prefRank=d=>commonPrefs.includes(d.key)?commonPrefs.indexOf(d.key):commonPrefs.length;
prefs.sort((a,b)=>prefRank(a)-prefRank(b)||a.group.localeCompare(b.group)||a.name.localeCompare(b.name));
const prefByKey=new Map(prefs.map(d=>[d.key,d]));
const prefNumber=d=>typeof d.base==='number';
const prefLabel=(value,d)=>typeof value==='boolean'?value?'On':'Off':typeof value==='number'?fileNumber(value)+(d?.key==='context.attachment_warning'?' tokens':d?.key==='context.warning'?'%':''):String(value??'Managed');
const prefToken=v=>typeof v==='string'?v==='Ask first'?'ask':v.toLowerCase().replace(/ /g,'-'):v;
function prefParse(d,val){
 if(prefNumber(d))return Number.isSafeInteger(val)&&val>=d.values[0]&&val<=d.values[1]?val:undefined;
 if(typeof val!==typeof d.base)return;
 return d.values.find(x=>x===val||typeof val==='string'&&[x.toLowerCase(),prefToken(x)].includes(val.toLowerCase()))
}
function fromText(d,t){
 const v=t.trim();
 return prefParse(d,prefNumber(d)?(/^\d+$/.test(v)?Number(v):NaN):typeof d.base==='boolean'?({true:true,on:true,false:false,off:false})[v.toLowerCase()]:v)
}
const prefSlug=v=>fileName(v.root);
const prefPrefix=(s,v,scope)=>scope==='user'?'':scope==='repo'?'repo.'+prefSlug(v)+'.':'agent.'+prefSlug(v)+'.'+s.identity+'.';
const keyAlias=k=>({__proto__:null,model:'models.model',effort:'models.effort',autocompact:'context.autocompact'})[k]||k;
function nearestPref(key){
 function distance(a,b){
  let row=Array.from({length:b.length+1},(_,i)=>i);
  for(const c of a){let next=[row[0]+1];for(let j=1;j<=b.length;j++)next.push(Math.min(next[j-1]+1,row[j]+1,row[j-1]+(c!==b[j-1]?1:0)));row=next}
  return row.at(-1)
 }
 return prefs.map(d=>[distance(key.slice(0,80),d.key),d.key]).sort((a,b)=>a[0]-b[0])[0][1]
}
// TOML subset for the offline workshop: tables, dotted keys, one-line
// quoted strings, decimal integers and booleans. Keep original source spans.
function readPrefs(text,kind='user'){
 const entries=[],errors=[],warnings=[],fields=new Set(),tables=new Set();let table='',n=0;
 const lines=text.split(/\r?\n/);
 for(const line of lines){
  n++;const msg=t=>'Line '+n+' · '+t;
  if(/^\s*(?:#|$)/.test(line))continue;
  let m=/^\s*\[([\w-]+(?:\.[\w-]+)*)\]\s*(?:#.*)?$/.exec(line);
  if(m){table=m[1];if(tables.has(table)||fields.has(table)||[...fields].some(f=>table.startsWith(f+'.')))errors.push(msg('Repeated or conflicting table'));tables.add(table);continue}
  m=/^(\s*([\w-]+(?:\.[\w-]+)*)\s*=\s*)("(?:[^"\\]|\\.)*"|'[^']*'|true|false|[+-]?(?:0|[1-9](?:_?\d)*))(\s*(?:#.*)?)$/.exec(line);
  if(!m){errors.push(msg('Expected a table or key = scalar value'));continue}
  const full=(table?table+'.':'')+m[2];
  if(fields.has(full)||tables.has(full)||[...fields].some(f=>full.startsWith(f+'.')||f.startsWith(full+'.'))||[...tables].some(f=>f.startsWith(full+'.'))){errors.push(msg('Duplicate setting or table'));continue}
  fields.add(full);
  let val;
  try{val=m[3][0]==="'"?m[3].slice(1,-1):m[3][0]==='"'?JSON.parse(m[3]):m[3]==='true'?true:m[3]==='false'?false:Number(m[3].replaceAll('_',''))}catch{errors.push(msg('Invalid string escape'));continue}
  let key=full,scope='user',root='',actor='';
  const parts=key.split('.');
  if(parts[0]==='agent'){scope='agent';root=parts[1];actor=parts[2];key=parts.slice(3).join('.')}
  if(parts[0]==='agents'){scope='agent';actor=parts[1];key=parts.slice(2).join('.')}
  if(parts[0]==='repo'){scope='repo';root=parts[1];key=parts.slice(2).join('.')}
  key=keyAlias(key);
  const d=prefByKey.get(key);
  if(kind==='policy'){
   const extension=d&&/^(mcp|plugins)\./.test(key);
   if(extension){
    if(scope!=='user'||!(val===false&&typeof d.base==='boolean'||val==='hidden'&&d.values.includes('Hidden'))){errors.push(msg('Invalid organization restriction'));continue}
   }else if(scope!=='user'||!d||!['tools.index','output.copy','sessions.history','sessions.drafts','permissions.mode','permissions.network'].includes(key)||
     !(val===false&&typeof d.base==='boolean'||key==='permissions.mode'&&val==='plan'||key==='permissions.network'&&val==='blocked')){
    errors.push(msg('Invalid organization restriction'));continue
   }
  }else if(kind==='project'){
   if(scope!=='user'||!d?.project){warnings.push(msg('Skipped · outside project allowlist'));continue}
  }else{
   if(/(?:credential|password|secret|api[_-]?key|access[_-]?token)/i.test(key)){errors.push(msg('Use host credential storage'));continue}
   if(!d){warnings.push(msg('Unknown key · Try '+nearestPref(key)));continue}
   if(!d.allowed.includes(scope)||key==='permissions.mode'){errors.push(msg('Scope unavailable for '+key));continue}
  }
  const value=key==='permissions.network'?'Blocked':prefParse(d,val);
  if(value===undefined){errors.push(msg('Invalid '+key+(prefNumber(d)?' · '+d.values.join('–'):'')));continue}
  if(entries.some(e=>e.scope===scope&&e.actor===actor&&e.root===root&&e.key===key)){errors.push(msg('Duplicate setting'));continue}
  entries.push({key,value,scope,actor,root,table,full,index:n-1,left:m[1],right:m[4]})
 }
 return {entries,errors,warnings,text,lines}
}
function patchPref(src,s,v,d,scope,value){
 const doc=readPrefs(src),full=prefPrefix(s,v,scope)+d.key;
 if(doc.errors.length)throw Error(doc.errors[0]);
 const row=doc.entries.find(e=>e.key===d.key&&e.scope===scope&&e.root===(scope==='user'?'':prefSlug(v))&&e.actor===(scope==='agent'?s.identity:''));
 const lines=doc.lines,eol=src.includes('\r\n')?'\r\n':'\n',literal=JSON.stringify(prefToken(value));
 if(row){
  if(value===undefined){if(row.right.trim())lines[row.index]=row.right.trimStart();else lines.splice(row.index,1)}
  else lines[row.index]=row.left+literal+row.right
 }else if(value!==undefined){
  const i=full.lastIndexOf('.'),section=full.slice(0,i),assignment=full.slice(i+1)+' = '+literal;
  // A dotted assignment can implicitly define the table. In that
  // case insert another dotted key under the original parent.
  const parent=lines.findIndex(x=>x.trim().startsWith(section+'.'));
  if(parent>=0&&lines.slice(0,parent).every(x=>!x.trim().startsWith('['))){
   lines.splice(parent,0,full+' = '+literal);return lines.join(eol)
  }
  const at=lines.findIndex(x=>x.trim().split('#')[0].trim()==='['+section+']');
  if(at>=0)lines.splice(at+1,0,assignment);
  else{
   const base=src.trimEnd();
   return (base?src+(src.endsWith('\n')?'':eol)+eol:'')+'['+section+']'+eol+assignment+eol
  }
 }
 return lines.join(eol)
}
function prefsIO(s){
 return s.store?.prefs||s.memoryPrefs
}
function readSource(s,which){
 const io=prefsIO(s);
 try{return String(io?.read(which)??'')}catch{return '!! unreadable configuration'}
}
function prefsCandidate(s){
 const docs={};
 for(const kind of ['user','project','policy']){
  const text=kind==='project'&&s.gate!=='open'?'':readSource(s,kind);
  docs[kind]=readPrefs(text,kind)
 }
 const errors=[],warnings=[];
 for(const [k,doc] of Object.entries(docs)){
  for(const t of doc.errors)errors.push(k+' · '+t);
  for(const t of doc.warnings)warnings.push(k+' · '+t)
 }
 return {docs,errors,warnings}
}
function prefWatch(s){
 const config=s.config;
 if(!config||s.gate!=='open')return;
 if(!Object.keys(config.docs).some(k=>config.docs[k].text!==readSource(s,k))){
  config.pending=null;s.policyHold=!!config.docs.policy.errors.length;return
 }
 const next=prefsCandidate(s);config.pending=next;
 s.policyHold=!!(config.docs.policy.errors.length||next.docs.policy.errors.length||next.docs.policy.text!==config.docs.policy.text)
}
function initPrefs(s){
 const c=s.config=prefsCandidate(s),io=prefsIO(s);
 s.policyHold=!!c.docs.policy.errors.length;
 c.cli={};
 for(const pair of io?.cli||[]){
  const sep=pair.indexOf('='),key=pair.slice(0,sep),d=prefByKey.get(key),value=d&&fromText(d,pair.slice(sep+1));
  if(sep<1||!d||value===undefined||!d.allowed.length||d.sensitive)c.warnings.push('Invalid or restricted launch setting');
  else c.cli[key]=value
 }
 if(io?.volatile)c.warnings.push('Storage disabled · Preferences last until this page closes');
 if(c.errors.length){
  for(const k of ['user','project'])if(c.docs[k].errors.length){
   if(k==='project'&&!io?.trusted)continue;
   let last='';try{last=io?.last?.(k)||''}catch{}
   const old=readPrefs(last,k);c.docs[k].entries=old.errors.length?[]:old.entries
  }
 }else rememberPrefs(s);
 s.styleInitial={min:s.min,graphics:s.graphics};
}
function rememberPrefs(s){
 const io=prefsIO(s);
 for(const k of ['user','project']){
  const doc=s.config.docs[k];
  if(doc.errors.length||k==='project'&&!io?.trusted)continue;
  // Only known keys and validated values belong in the recovery snapshot.
  const safe=doc.entries.map(e=>e.full+' = '+JSON.stringify(prefToken(e.value))).join('\n');
  try{io?.remember?.(k,safe)}catch{}
 }
}
function prefLayers(s,v){
 const layers={policy:{},cli:{...s.config.cli},session:{},agent:{},repo:{},user:{},project:{},base:{}};
 for(const d of prefs)layers.base[d.key]=d.base;
 layers.policy['permissions.network']='Blocked';
 for(const kind of ['project','user','policy']){
  const list=s.config.docs[kind].entries;
  for(const e of [...list].sort((a,b)=>Number(!!a.root)-Number(!!b.root))){
   if(e.root&&e.root!==prefSlug(v)||e.actor&&e.actor!==s.identity||kind==='project'&&v.root!==defaultRoot)continue;
   layers[kind==='user'?e.scope:kind][e.key]=e.value
  }
 }
 return layers
}
function prefSource(v,key){return prefOrder.find(id=>v.settings?.[id]?.[key]!==undefined)||'base'}
function prefValue(v,key){return v.settings?.[prefSource(v,key)]?.[key]??prefByKey.get(key)?.base}
function prefLocked(v,key){return ['policy','cli'].includes(prefSource(v,key))}
function initConversation(s,v,reload=false){
 if(!s.config||v.settings&&!reload)return;
 const prev=v.settings,lay=prefLayers(s,v);
 if(prev)lay.session=prev.session;
 else{
  if(v.override!=null)lay.session['models.model']=prefModels[v.override];
  if(v.permission!=null)lay.session['permissions.mode']=permissions[v.permission];
  if(v.policy!=null)lay.session['context.autocompact']=prefByKey.get('context.autocompact').values[v.policy];
 }
 v.settings=lay;
 if(!reload){
  const r=repository(s,v);
  if(!r.saving&&!r.unavailable&&lay.agent['sessions.history']==null)lay.agent['sessions.history']=false;
  if(!s.config.docs.user.text&&v===current(s)){
   const w=workspace(s);if(w.limit!==4000)lay.agent['context.attachment_warning']=w.limit
  }
 }
 setRuntimePrefs(s,v,null)
}
function setRuntimePrefs(s,v,only){
 const get=key=>prefValue(v,key),changed=key=>!only||only===key;
 if(changed('context.autocompact'))v.policy=prefByKey.get('context.autocompact').values.indexOf(get('context.autocompact'));
 if(changed('sessions.isolation'))v.isolate=get('sessions.isolation')!=='Continuous';
 if(changed('models.model')){
  const id=prefModels.indexOf(get('models.model'));
  v.configModel=id;
  if(prefSource(v,'models.model')==='session')v.override=id;
  else delete v.override
 }
 if(changed('models.fallback')){
  const id=prefModels.indexOf(get('models.fallback'));if(id>=0)v.backup=id;else delete v.backup
 }
 if(changed('permissions.mode'))v.permission=permissions.indexOf(get('permissions.mode'));
 if(v!==current(s))return;
 if(changed('appearance.style')&&(only||prefSource(v,'appearance.style')!=='base'||s.styleConfigured)){
  s.min=get('appearance.style')==='Minimal';s.styleConfigured=true
 }
 if(changed('appearance.glyphs')&&(only||prefSource(v,'appearance.glyphs')!=='base'||s.glyphConfigured)){
  s.graphics=get('appearance.glyphs')==='ASCII'?false:s.store?.graphics??true;s.glyphConfigured=true
 }
 if(changed('appearance.artwork'))s.scene=get('appearance.artwork')?'horizon':'plain';
 if(changed('appearance.animation'))s.motion=get('appearance.animation');
 if(changed('tools.index'))s.indexOff=!get('tools.index');
 if(changed('output.wrap'))s.wrap=get('output.wrap');
 if(changed('sessions.history')){
  const repo=repository(s);
  if(!repo.unavailable&&repo.saving!==get('sessions.history'))saveRecall(s,repo,get('sessions.history'))
 }
 if(changed('context.attachment_warning'))workspace(s).limit=get('context.attachment_warning');
}
function prefNotice(s){
 return s.policyHold?'Invalid or changed policy · Execution paused':s.config.pending?'Config changed · Review before reloading':
 s.config.errors[0]||s.config.warnings[0]||''
}
function commitPref(s,d,scope,value){
 const v=current(s),layer=v.settings[scope],io=prefsIO(s);
 if(!d.allowed.includes(scope)||prefLocked(v,d.key))throw Error('This setting is locked');
 if(['appearance.period','appearance.comma'].includes(d.key)&&value&&value!=='Off'&&prefValue(v,d.key.endsWith('period')?'appearance.comma':'appearance.period')===value)throw Error('Shortcut already assigned');
 const simulated={...v,settings:{...v.settings,[scope]:{...layer,[d.key]:value}}};
 const effective=prefValue(simulated,d.key);
 if(d.key==='models.model'){
  const id=prefModels.indexOf(effective);
  if(locked(s,id)||tooLong(s,id))throw Error('Model unavailable or context too large · Open F7')
 }
 if(d.key==='models.fallback'&&effective!=='Off'&&fallbackProblem(s,v,prefModels.indexOf(effective)))throw Error('Choose another available provider with enough context');
 if(d.key==='models.effort'&&effective!=='Model default'&&!profiles[choice(s)][1].includes(effective))throw Error('Unsupported effort for this model');
 if(scope!=='session'){
  const raw=s.config.docs.user.text;
  if(readSource(s,'user')!==raw)throw Error('File changed · Review /config reload first');
  const next=patchPref(raw,s,v,d,scope,value),doc=readPrefs(next);
  if(doc.errors.length)throw Error(doc.errors[0]);
  io.write(next,raw);s.config.docs.user=doc;
  rememberPrefs(s);
  if(scope==='repo'&&d.key==='models.model')repository(s).model=value===undefined?null:prefModels.indexOf(value);
  if(scope==='user'&&d.key==='models.model')s.global=value===undefined?0:prefModels.indexOf(value)
 }
 if(value===undefined)delete layer[d.key];else layer[d.key]=value;
 if(d.key==='models.effort'){
  delete v.effortFor;
  if(effective==='Model default')delete s.saved[choice(s)]
 }
 // Recall is one shared list for an agent and a checkout.
 if(d.key==='sessions.history'){
  for(const x of s.list)if(x.root===v.root&&x.settings){
   if(value===undefined)delete x.settings.agent[d.key];else x.settings.agent[d.key]=value
  }
 }
 if(d.key.startsWith('appearance.')&&scope==='user')for(const x of s.list)if(x.settings){
  if(value===undefined)delete x.settings.user[d.key];else x.settings.user[d.key]=value
 }
 setRuntimePrefs(s,v,d.key);
 if(/^(mcp|plugins)\./.test(d.key)&&v.ext){
  const e=extById[d.key.split('.')[1]];
  if(e&&(!extEnabled(v,e)||effective==='Hidden'))extCancel(s,v,e,'Access restricted')
 }
 if(d.key==='sessions.drafts'&&!effective)s.draftIssue=false;
 return prefSource(v,d.key)
}
function quickPref(s,key,val,scope='session'){
 if(!s.config||!current(s).settings)return true;
 try{commitPref(s,prefByKey.get(key),scope,val);return true}
 catch(e){s.notice=e.message.slice(0,44);return false}
}
function sanitizePrefs(v){
 let out='# zrig workshop · effective preferences\n',last='';
 for(const d of [...prefs].sort((a,b)=>a.key.localeCompare(b.key))){
  if(d.sensitive||!d.allowed.length||!d.allowed.includes('user')||prefLocked(v,d.key)||prefSource(v,d.key)==='session')continue;
  const parts=d.key.split('.'),name=parts.pop(),group=parts.join('.');
  if(last!==group)out+='\n['+group+']\n';
  last=group;out+=name+' = '+JSON.stringify(prefToken(prefValue(v,d.key)))+'\n'
 }
 return out
}

const settingHints={
 'context.autocompact':['Compact between steps when needed.','Ask before summarizing older work.','Wait for me to compact or switch.'],
 'appearance.style':['Mountain scene and activity indicators.','A quiet, compact composer.'],
 'composer.enter':['Shift+Enter adds a line.','Ctrl+Enter sends. Ctrl+G steers.']
};
const prefLinks={'context.autocompact':'F6 Usage','context.warning':'F6 Usage','models.model':'F7 Model','models.effort':'F7 Model','models.fallback':'F6 Usage','subagents.concurrency':'F4 Subagents','output.wrap':'F5 Output','permissions.mode':'Ctrl+O','permissions.network':'Ctrl+O','context.attachment_warning':'@ Files','sessions.history':'/recall'};
const scopeName={session:'This session',agent:'This agent in repo',repo:'This repository',user:'My default'};
const settingImpact=(s,id)=>({session:'Only the current conversation',agent:s.identity+' in '+current(s).root,repo:'My agents in '+current(s).root,user:'All my repositories and agents'})[id];
const prefRows=(v,d)=>prefOrder.filter(id=>d.allowed.includes(id)||v.settings[id][d.key]!==undefined);
function matchingPrefs(s){
 const p=s.settings,v=current(s),q=p.query.toLowerCase().trim();
 return prefs.filter(d=>{
  if(p.overrides&&!(d.allowed.some(k=>v.settings[k][d.key]!==undefined)||['project','cli'].includes(prefSource(v,d.key))))return false;
  if(!q)return !d.advanced||p.overrides||p.inspect;
  const hay=[d.key,d.group,d.name,d.tags,d.help].join(' ').toLowerCase();
  return q.split(/\s+/).every(w=>hay.includes(w))
 })
}
function openSettings(s,q='',inspect=false){
 if(['approve','ask'].includes(s.overlay))s.waiting=s.overlay;
 s.overlay='settings';s.mode='chat';s.focus=-1;s.notice='';
 s.settings={page:'list',query:q,pick:0,overrides:false,inspect,info:'',error:''}
}
function chooseSetting(s,d,scope){
 const v=current(s),p=s.settings;
 p.d=d;p.fixed=scope;p.info='';p.error='';
 if(!d.allowed.length||prefLocked(v,d.key)){p.page='source';p.source=0;return}
 if(d.key==='permissions.mode'){openPermissions(s);return}
 const val=scope&&v.settings[scope][d.key]!==undefined?v.settings[scope][d.key]:prefValue(v,d.key);
 p.val=val;p.page='choose';p.number=String(val);p.replace=true;p.index=Math.max(0,d.values.indexOf(val))
}
function scopeSetting(s){
 const p=s.settings,v=current(s),d=p.d;
 p.pos=Math.max(0,d.allowed.indexOf(p.fixed||prefSource(v,d.key)));
 p.page='scope';p.error=''
}
function directSetting(s,text){
 const m=/^([\w.-]+)(?:\s+|=)(.*)$/.exec(text);
 const d=prefByKey.get(m?.[1]||text);
 openSettings(s,d?.key||text.split(' ')[0]);const p=s.settings;
 if(!d){p.error='Unknown key · Try '+nearestPref(text.split(' ')[0]);return}
 chooseSetting(s,d);
 if(d.key==='permissions.mode'){
  const v=fromText(d,m?.[2]||'');if(v)s.permIndex=permissions.indexOf(v);return
 }
 if(p.page!=='choose'||!m)return;
 const value=fromText(d,m[2]);
 if(value===undefined){p.error='Invalid value · Select a supported choice';return}
 p.val=value;p.index=d.values.indexOf(value);p.number=String(value);scopeSetting(s)
}
const configCommands=['check','edit','export','path','reload'];
const configHelp=['Validate without applying.','Open personal TOML preferences.','Save a sanitized TOML file.','Show preference file locations.','Review and load external changes.'];
Object.assign(argumentProviders,{
 settings:{label:'Find settings',verb:'Open',freeText:true,suggest:(s,q)=>[{name:q||'All',value:q,note:'Filter by setting, purpose or category.'}],run:(s,a)=>openSettings(s,a.value)},
 set:{label:'Set preference',verb:'Review',freeText:true,suggest:(s,q)=>[{name:q||'key value',value:q,note:'Example   /set context.autocompact ask'}],run:(s,a)=>directSetting(s,a.value)},
 config:{label:'Configuration',verb:'Open',empty:'Choose check, edit, export, path or reload.',suggest:()=>configCommands.map((name,i)=>({name,note:configHelp[i]})),run:(s,a)=>configCommand(s,a.name)}
});
function configCommand(s,cmd){
 openSettings(s,'',true);
 if(!cmd)return;
 const p=s.settings,io=prefsIO(s);p.page=cmd;p.offset=0;
 if(cmd==='edit'){
  try{
   if(io.edit){io.edit();cmd=p.page='reload'}
   else{
    const text=readSource(s,'user');
    if(text==='!! unreadable configuration')throw Error('Cannot read the personal configuration.');
    if(/(?:credential|password|secret|api[_-]?key|access[_-]?token)\s*=/i.test(text))throw Error('Remove inline credentials in the source before editing.');
    p.original=text;p.doc={};setDraft(p.doc,text||'# Personal zrig preferences\n');return
   }
  }catch(e){p.page='message';p.error=e.message;return}
 }
 if(cmd==='path')p.lines=io.paths;
 if(cmd==='check'||cmd==='reload'){
  p.candidate=prefsCandidate(s);p.lines=[...p.candidate.errors,...p.candidate.warnings];
  const staged={...s,config:{...p.candidate,cli:s.config.cli}},v=current(s),layers=prefLayers(staged,v);
  layers.session=v.settings.session;
  p.changes=prefs.filter(d=>prefValue(v,d.key)!==prefValue({settings:layers},d.key));
  if(cmd==='reload'&&p.candidate.docs.policy.text!==s.config.docs.policy.text)
   p.lines.push('Organization policy · Applies to all open agents');
  if(cmd==='reload')p.lines.push(...p.changes.map(d=>d.name+' · '+prefLabel(prefValue(v,d.key))+' → '+prefLabel(prefValue({settings:layers},d.key))));
  p.review=p.changes.some(d=>d.sensitive)||p.candidate.docs.policy.text!==s.config.docs.policy.text;
  if(!p.lines.length)p.lines=[cmd==='check'?'All available files passed validation.':'No value changes in this session.'];
  prefWatch(s)
 }
}
function applyPrefPolicy(s){
 const active=s.active;
 for(const v of s.list){
  if(!v.settings)continue;
  s.active=v.id;v.settings.policy=prefLayers(s,v).policy;
  setRuntimePrefs(s,v,'permissions.mode');
  if(v.permission===1&&v.job?.state==='running'&&!['plan','tour'].includes(v.job.kind))
   finishWork(s,v,'Policy requires Plan. Execution stopped.',true);
 }
 s.active=active;
 for(const key of ['tools.index','sessions.history'])setRuntimePrefs(s,current(s),key)
}
function reloadPrefs(s){
 const p=s.settings,next=p.candidate;
 if(Object.keys(next.docs).some(k=>next.docs[k].text!==readSource(s,k))){configCommand(s,'reload');s.settings.error='Files changed again · Review the latest values';return}
 if(next.errors.length)return;
 s.config={...next,cli:s.config.cli};s.policyHold=false;rememberPrefs(s);
 const v=current(s);initConversation(s,v,true);
 applyPrefPolicy(s);
 openSettings(s);s.settings.info='✓ Reloaded · Personal settings applied here'
}
function saveSetting(s,scope,val){
 const p=s.settings,v=current(s),d=p.d;
 try{
  const source=commitPref(s,d,scope,val);
  p.info=(val===undefined?'✓ Removed':'✓ Saved')+' · '+(source!==scope&&val!==undefined?prefScopes[source]+' still takes precedence':settingImpact(s,scope));
  if(p.extensions){extResume(s,p.info);return}
  p.page='list';p.preview=null;p.error='';
  p.pick=Math.min(p.pick,Math.max(0,matchingPrefs(s).length-1))
 }catch(e){p.error=e.message}
}
function settingsKey(s,k){
 const p=s.settings,v=current(s),d=p.d,page=p.page,io=prefsIO(s);
 const ch=k.length===1?k.toLowerCase():k;
 if(k==='Escape'){
  p.error='';p.info='';
  if(p.extensions&&['source','list','choose'].includes(page)&&!p.fixed){extResume(s);return}
  if(page==='list'||['message','path','check','reload','edit','export'].includes(page))s.overlay='';
  else if(page==='scope')p.page='choose';
  else if(page==='reset')p.page='source';
  else if(page==='review')p.page=p.before;
  else p.page=p.fixed&&page==='choose'?'source':'list';
  return
 }
 if(/^F(?:[1-9]|10)$/.test(k))return;
 p.error='';p.info='';
 if(k.startsWith('cfgRow:')){
  const i=+k.slice(7);
  if(page==='list')p.pick=i;if(page==='source')p.source=i;if(page==='scope')p.pos=i;
  if(page==='choose'){p.index=i;p.val=d.values[i]}
  k='Enter'
 }
 const nav=(n,i,count=5)=>selectRow(k,n,i,count);
 if(page==='list'){
  const rows=matchingPrefs(s),item=rows[p.pick];
  if(k==='Tab'){p.overrides=!p.overrides;p.pick=0;return}
  if(k==='Enter'&&item){
   if(!p.inspect){chooseSetting(s,item);return}
   k=' '
  }
  if((k===' '||k==='Space')&&item){
   p.page='source';p.d=item;p.source=Math.max(0,prefRows(v,item).indexOf(prefSource(v,item.key)));return
  }
  if(k==='Backspace'||k.length===1||k.startsWith('prefInput:')||k.startsWith('paste:')){
   p.query=(k==='Backspace'?p.query.slice(0,-1):k.startsWith('prefInput:')?k.slice(10):p.query+(k.startsWith('paste:')?k.slice(6):k)).slice(0,60);
   p.pick=0;return
  }
  p.pick=nav(rows.length,p.pick);return
 }
 if(page==='source'){
  const ids=prefRows(v,d);p.source=nav(ids.length,p.source);const id=ids[p.source];
  if(k==='Enter'||k==='Delete'){
   if(!d.allowed.includes(id)||prefLocked(v,d.key)||p.inspect){p.error='Read only · Change preferences in Settings';return}
   if(k==='Delete'){
    if(v.settings[id][d.key]===undefined||d.key==='permissions.mode'){p.error='No removable preference at this level';return}
    p.page='reset';p.scope=id
   }else chooseSetting(s,d,id)
  }
  return
 }
 if(page==='choose'){
  if(prefNumber(d)){
   if(k==='Backspace'){p.number=p.number.slice(0,-1);p.replace=false}
   if(/^\d$/.test(k)||k.startsWith('paste:')||k.startsWith('prefInput:')){
    p.number=(k.startsWith('prefInput:')?k.slice(10):(p.replace?'':p.number)+(k.startsWith('paste:')?k.slice(6):k)).slice(0,12);
    p.replace=false
   }
   p.val=fromText(d,p.number);
   if(p.val===undefined){p.error='Enter an integer from '+d.values.join(' to ');return}
  }else{
   p.index=nav(d.values.length,p.index);p.val=d.values[p.index]
  }
  if(k==='Enter')scopeSetting(s);
  return
 }
 if(page==='scope'||page==='reset'){
  if(page==='scope'){p.pos=nav(d.allowed.length,p.pos);p.scope=d.allowed[p.pos]}
  if(k==='Enter'){
   const value=page==='reset'?undefined:p.val;
   if(d.sensitive){p.before=page;p.proposed=value;p.page='review'}
   else saveSetting(s,p.scope,value)
  }
  return
 }
 if(page==='review'){if(ch==='y')saveSetting(s,p.scope,p.proposed);return}
 if(page==='edit'){
  if(k==='configSave'){
   try{
    const next=readPrefs(p.doc.draft);
    if(next.errors.length)throw Error(next.errors[0]);
    io.write(p.doc.draft,p.original);configCommand(s,'reload')
   }catch(e){p.error=e.message}
  }else if(k==='ArrowUp'||k==='ArrowDown')vertical(p.doc,64,k==='ArrowUp'?-1:1);
  else if(!editText(p.doc,k==='Enter'?'newline':k,true)&&k.length===1)replaceRange(p.doc,p.doc.cursor,p.doc.cursor,k);
  return
 }
 if(page==='export'&&k==='Enter'&&!p.file){
  try{
   const name='zrig-preferences-'+Date.now()+'.toml';
   io.export(name,sanitizePrefs(v));p.file=name
  }catch{p.error='Could not export preferences'}
  return
 }
 if(page==='reload'&&!p.candidate.errors.length&&ch===(p.review?'y':'Enter'))reloadPrefs(s);
 else if(p.lines)p.offset=nav(Math.max(0,p.lines.length-5),p.offset)
}
function drawSettings(s,{frame,line,put,end,band,clip,preview}){
 const v=current(s),p=s.settings,d=p.d,page=p.page,who=s.identity+' · '+v.root;
 const label=(val,def=d)=>prefLabel(val,def);
 const action=(x,t,id,c=sky)=>put(x,16,t,c,1,null,id);
 const back=(t='Esc Back')=>end(16,t,dim,'Escape');
 const note=(text,c=fg)=>{band(14,4,68,navy);put(5,14,clip(text,66),c,1)};
 const range=(n,i,size=5)=>Math.max(0,Math.min(i-2,n-size));
 const choiceRow=(y,i,on)=>line(y,on,'cfgRow:'+i);
 if(page==='list'){
  const rows=matchingPrefs(s),total=rows.length,start=range(total,p.pick),item=rows[p.pick];
  frame(p.inspect?'Configuration':p.overrides?'Settings · Overrides':'Settings',who,sky);
  put(5,6,'',sky,1);put(8,6,p.query.slice(-35)||' Filter by name or purpose',p.query?fg:dim,1);
  put(8+Math.min(35,p.query.length),6,' ',base,0,sky);
  end(6,total>5?(start+1)+'–'+(start+5)+' / '+total:total+(total===1?' match':' matches'));
  put(7,7,'Setting',dim);put(34,7,'Current value',dim);put(55,7,'Source',dim);
  rows.slice(start,start+5).forEach((r,i)=>{
   const y=8+i,on=item===r,src=prefSource(v,r.key);
   choiceRow(y,start+i,on);
   put(7,y,clip(r.name,25),on?sky:fg,on);put(34,y,clip(label(prefValue(v,r.key),r),19),on?mint:fg,on);
   const locked=prefLocked(v,r.key)||!r.allowed.length;
   put(55,y,locked?'▣ '+(r.key==='models.credentials'?'Host':r.key==='permissions.network'?'Project':prefScopes[src]):prefScopes[src],locked?amber:src==='agent'?purple:dim);
   const idx=r.name.toLowerCase().indexOf(p.query.toLowerCase());
   if(p.query&&idx>=0&&idx<24)put(7+idx,y,r.name.slice(idx,Math.min(24,idx+p.query.length)),base,1,mint)
  });
  if(item){
   put(5,13,clip(item.group+'  /  '+item.key+(item.advanced?'  ·  Advanced':''),65),purple);
   if(total===1){
    put(7,10,item.group+(prefLinks[item.key]?'  /  '+prefLinks[item.key]:''),sky,1);
    put(7,11,clip(item.help,63),fg)
   }
   note(p.info||settingHints[item.key]?.[item.values.indexOf(prefValue(v,item.key))]||(total===1?'Use Space to inspect each source.':item.help),p.info?mint:fg)
  }else put(6,10,rows.length?'Choose a setting.':p.overrides?'No matching overrides. Tab shows all settings.':'No matches. Try tokens, history or appearance.',dim);
  put(5,16,'↑ ↓',dim);action(11,p.inspect?'Enter Why':'Enter Edit','Enter',mint);action(24,'Space Why','Space');action(37,p.overrides?'Tab All':'Tab Overrides','Tab',purple);back('Esc Close')
 }else if(page==='choose'){
  frame(d.name,d.group+(prefLinks[d.key]?' · '+prefLinks[d.key]:''),sky);
  put(5,6,clip(d.help,65),fg);const now=prefValue(v,d.key);
  if(prefNumber(d)){
   put(6,8,'Current',dim);put(24,8,label(now),fg);
   put(6,10,'New value',dim);put(24,10,p.number,sky,1,p.replace?cursorBG:night);
   put(24+p.number.length,10,' ',base,0,mint);put(39,10,d.key.includes('attachment')?'tokens':d.key.includes('warning')?'percent':'workers',dim);
   put(6,12,'Range   '+d.values.map(fileNumber).join(' – '),dim)
  }else{
   const start=range(d.values.length,p.index);
   d.values.slice(start,start+5).forEach((val,i)=>{
    const y=8+i,n=start+i;
    choiceRow(y,n,n===p.index);put(7,y,label(val),n===p.index?sky:fg,1);
    if(settingHints[d.key])put(d.key==='composer.enter'?23:21,y,clip(settingHints[d.key][n],d.key==='composer.enter'?36:39),fg);
    if(val===now)end(y,'✓ Current',mint)
   });
   if(d.group==='Appearance')preview(d.key,p.val)
  }
  note('Preview   '+label(now)+'  →  '+label(p.val),sky);
  put(5,16,prefNumber(d)?'Type value':'↑ ↓ Choose',dim);action(19,'Enter Choose scope','Enter',mint);back()
 }else if(page==='scope'){
  frame('Where should this apply?',d.name,purple);
  put(5,7,label(prefValue(v,d.key))+'  →  '+label(p.val),mint,1);
  d.allowed.forEach((id,i)=>{
   const y=i+9;choiceRow(y,i,i===p.pos);put(7,y,scopeName[id],i===p.pos?sky:fg,1);put(29,y,settingImpact(s,id),i===p.pos?fg:dim)
  });
  const id=d.allowed[p.pos],src=prefSource(v,d.key);
  note(prefOrder.indexOf(src)<prefOrder.indexOf(id)?'Still overridden by '+prefScopes[src]+' here.':id==='session'?'Only this session changes.':id==='user'&&d.group==='Appearance'?'This window and future launches.':'Applies here and in new matching sessions.',mint);
  put(5,16,'↑ ↓ Scope',dim);action(20,d.sensitive?'Enter Review':'Enter Save','Enter',mint);back()
 }else if(page==='source'){
  const src=prefSource(v,d.key),ids=prefRows(v,d),start=range(ids.length,p.source,6);
  frame('Why '+label(prefValue(v,d.key))+'?',d.name,purple);
  put(5,6,clip(d.key,63),sky);
  ids.slice(start,start+6).forEach((id,i)=>{
   const y=7+i,val=v.settings[id][d.key];choiceRow(y,start+i,start+i===p.source);
   put(7,y,scopeName[id]||prefScopes[id],id===src?sky:fg,1);put(31,y,val===undefined?'Inherit':label(val),id===src?mint:dim);
   if(id===src)end(y,'✓ In use',mint)
  });
  const id=ids[p.source];
  note(d.key==='permissions.network'?'Project rule · Ctrl+O opens sandbox details.':d.key==='models.credentials'?'Managed by the host. No credential values are displayed.':prefLocked(v,d.key)?(src==='cli'?'Process override · Ends on exit.':'Locked by organization policy.'):settingImpact(s,id)||'Inherited when no higher preference applies.',purple);
  put(5,16,'↑ ↓ Choose',dim);
  if(!p.inspect&&d.allowed.length&&!prefLocked(v,d.key)){action(18,'Enter Edit','Enter',mint);action(31,'Del Reset…','Delete',amber)}
  back()
 }else if(page==='reset'||page==='review'){
  const reset=page==='reset'||p.before==='reset',id=p.scope;
  const trial={settings:{...v.settings,[id]:{...v.settings[id],[d.key]:reset?undefined:p.val}}};
  frame(page==='review'?'Review change':'Remove override?',d.name,amber);
  put(5,7,settingImpact(s,id),fg,1);put(5,9,'Current',dim);put(26,9,label(prefValue(v,d.key)),fg);end(9,prefScopes[prefSource(v,d.key)]);
  put(5,10,reset?'After reset':'After save',dim);put(26,10,label(prefValue(trial,d.key)),mint,1);end(10,prefScopes[prefSource(trial,d.key)]);
  put(5,12,clip(d.help,65),fg);
  note(({models:'Future requests may use another provider or account.',sessions:'Saved data stays on disk. New data follows this setting.',plugins:'Applies to future plugin actions in this scope.',mcp:'Tool access changes on the next call. Writes always ask.',output:'Selected text may be sent to the device clipboard.'})[d.group.toLowerCase()]||'Other open sessions keep their settings.',amber);
  action(5,page==='review'?'Y Confirm':'Enter Remove override',page==='review'?'y':'Enter',amber);back('Esc Cancel')
 }else if(page==='edit'){
  frame('Personal TOML','config.toml',sky);
  const layout=draftLayout(p.doc,64),first=Math.max(0,layout.line-8);
  layout.rows.slice(first,first+9).forEach((r,i)=>{put(5,6+i,r.text,r.text.startsWith('#')?dim:fg);if(first+i===layout.line)put(5+layout.x,6+i,r.text[layout.x]||' ',base,1,mint)});
  action(5,'Ctrl+X Validate & save','configSave',mint);put(31,16,'Enter New line',dim);back('Esc Cancel')
 }else if(page==='export'){
  frame('Export preferences','TOML',sky);
  put(5,8,'Portable defaults only. No credentials, session changes,',fg);
  put(5,9,'sensitive settings, policy, grants or personal paths.',fg);
  note(p.file||'Export the current portable settings as personal defaults.',mint);
  if(!p.file)action(5,'Enter Export','Enter',mint);back()
 }else{
  const issues=p.candidate?.errors.length,items=p.lines||[];
  frame(({path:'Configuration paths',reload:'Review reload',check:'Check configuration'})[page]||'Configuration',issues?'Invalid':page==='path'?'Local files':'TOML',issues?amber:sky);
  items.slice(p.offset,p.offset+6).forEach((t,i)=>put(5,7+i,clip(t,66),issues?amber:fg));
  if(page==='reload'&&!issues){
   note(p.review?'Review privacy, account and policy changes before applying.':'Other open sessions keep their personal preferences.',p.review?amber:dim);
   action(5,p.review?'Y Confirm reload':'Enter Reload',p.review?'y':'Enter',mint)
  }else if(issues)note('Keeping the last valid preferences. Fix the file first.',amber);
  if(items.length>6)put(28,16,'↑ ↓ Scroll',dim);
  back()
 }
 if(p.error)note(p.error,amber)
}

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
const skies=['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'];let art=skies[0];

const imageId=100000+process.pid;
const apc=(cmd,body='')=>'\x1b_G'+cmd+(body?';'+body:'')+'\x1b\\';
const stars=[["iVBORw0KGgoAAAANSUhEUgAAAPAAAAAwCAYAAAAvvfcmAAAABHNCSVQICAgIfAhkiAAAAAFzUkdCAK7OHOkAAAPHSURBVHic7ZzPaxNBFMffxDXRW0gjeFFsjT+KCHr12oMXD96KQtX2KgjmIOil9FKhhwiC17YSUHr0D/BvqKAg2GB7zN+gSDwkmSbtZndmMr/e5vu5ZNidee/NTua9l7e7EdXalR4BAFhSCm0AAMAcbGAAGIMNDABjxOZ+L/M38NbSvD9rCsSb1y0iItp82wxtCkjh+rXbsv3r4HtQW6YBERgAxoi8KvSrr4daAreWFkaki/4HieNDpWF7cK507EP+/f2jpSuL1sZj2W6uf7ImF4BshEIfeyACA8AYbGAAGJPkhfyxlFiT0iA9Plsuy2PDdrlSISKiyvlz8lzvTP9Y9/eBsc5h6vzg/r1T55rrnyeOW1t9KdvbO++M9XvDb6bmmEJNxiuIwAAwRlRrC9mPUk7hHIUYL1iNHht+3rp7R567fKlORERHR1157Mf+N12tRETU2ngkj2RFXr7MStRiNs+pzNUfjAgMAGOwgQFgjIMU2jyHuDjfICKi7mHHWIY+zFI0Cez2i6LdnqeHCAwAY0R17qqH94Fj8brFsUNYmUpxrocd+NmBCAwAY7CBAWBMktdBBEkrHOnMFFugeUapN0OnM3P8z9P3fkEEBoAxuc9C6+Oz3O7a2/n0ppq6PN7e04fZukSTmeFJLABmimR8z7vyNhzkcrBxVCove3nJDZSVGshFBAaAMdjAADAmv4iVejrm1HWyPH1NKSM8vy4WvSwL34/s3jGns+G/H4jAADAm6W96G17Jhte1YIeVh4Tjl6E+zfjnoj7MjR1WMjMbMgxuDSICA8AYbGAAGJPk308MnYKFTM392a0rw33hJ465R5PeehgrUlp5IAIDwJjB20hxRCi1wkyoyKCZCcjuIeyd3XVZW30u29s7H073Lti6IAIDwBhsYAAYI2r1GxP+E0s33A+KDjnDnj19QUREux/fT6XH1phse33YZjZWTHW/2/W8fF1v0zH642K93ojAADBGzNVvavwvtJ+IpP2qnLZ3NLk5YUGHxehjxZ7Mbq7tSVWq2C2Sa5U2RnkqdmxCBAaAMSf+1E7VK+jeZHfjAd17VtUHKfzbYedBDnM7VFfIhR3u1l13Vv7tOHkGERgAxmADA8CYJK8AFCJdGTfJhX6DV8qUCmWuUkHVgpirFFChX86apUtwu7ZZNa92+4tsr6w8nChtefkJERHt7bUVLXRVkEMRC4DCIeoXFkduI9n+ka1XWjf2sKqyNKOWaqGq0VgkIqJO56dS/zTv67ooVdx1UdOq1C/AuqSrV5eLCAwAY7CBAWDMf1Q/ReIFzqwSAAAAAElFTkSuQmCC","iVBORw0KGgoAAAANSUhEUgAAAPAAAAAwCAYAAAAvvfcmAAAABHNCSVQICAgIfAhkiAAAAAFzUkdCAK7OHOkAAAQJSURBVHic7ZyxaxRBFMa/udtI1KDJ5RTSaUzUFDaWNioJ2FgIGoJCjEmpIJpCME1IEyFFBCHYaKIElJQ2YiOCYCkWFoIJ+DcI2tjE4pK9u9ze7szezOy+zfdrspmdefPNTWbey5vdU72VE9sghIiklLUAQkh6uIAJEQwXMCGCUYvftmP/B14aPelPTYGYe7wMAFh8Mpu1FBLB6eFz4fXPze+ZaukEemBCBKOSstCPPv4yMrg0Olg3rmr7gyqXG8rKTWWlchDe+/f3t1FfcSwv3AqvZ+ffWLNLSDzKa2/0wIQIhguYEMEESS6/MSQ2Nt7dDQDo7jkSlh08WgEAHO6rAgB6+o+H9za/fKpdqAZNaq+++u+XxscBAB9erIRlu6Hz1SsXWvTMzr9tq3Vm+mF4vbr2NHFsmeM3UnNMoQbjFXpgQgSjeiuD8Y9SdrA57iaxSqX6PqFKQVNZYxLr/PUpAMDwQFdYFhw4UPsZ1MrGxi6H9wa6/gAAPn+tJ9rm7j4AACwv3AzL4jyvXPaL1xI2zo7kmjemByZEMFzAhAjGQQidPoY41NO3Y6E1ibVbtt2Q1Lo4fgMA8P7l89R9igvRQqjbL5q6PQ+PHpgQwaje/lMe3gfOy65bHB0tp2sZ6bADdTSjr4MemBDBcAETIpggqYLKJKxw1Ges2QKNM5f9xvTpTI7/cfpeL/TAhAgm8Vloc3ym213vdj53U8O+PB7vmSNsXnITmfFJLEL2FUHzmne120iwK0Fjo1VZemXZzSgqTWGXHpgQwXABEyKY5CRW5O08h67t7Zn3FNHC8+tiubdl4e8jvnaew9ns/z7ogQkRTFBb9DZ2JRu7rgUdVh4Szr8N/WHmfyz6zdzosBKZ2bCR4miQHpgQwXABEyKYIPk8MesQLMvQ3J9uUxvuEz/5GHtuwlsPbVXEVRL0wIQIZudtpHx4KL3ETFaewTASCKtnoXf/zsvM9L3wenVtpbV2weaFHpgQwXABEyIYVameafOdWKbufifpkNDsztR9AMCr18866sdWm3i9PrSla6s6Ou92PS5fn3faNubt8vp50wMTIhjVXz1r8L3QfjyS8atyxrtjmsMJC31Y9D5W9MRWc60nslPNajn5rKLaaA/FjiZ6YEIEs+dL7XR3BdNDdjc7oPudVfdBCv867DzIkV6H7gy50OFu3k1H5V/H3jv0wIQIhguYEMEESQmgLMKVZkku+k/xSplWosxVKKibEHMVAmrUS5izaAtu5zYu57W+/i68npy81tbaxMRtAMDGxrqmQlcJOSaxCCkcqnpspOEYyfY/2Wap9dQ7rK4tQ6+lm6gaGhoBAGxt/dCqH7X7uk5KFXde9HrVqpfBvER3r2+XHpgQwXABEyKY/11fSeA1H0b6AAAAAElFTkSuQmCC","iVBORw0KGgoAAAANSUhEUgAAAPAAAAAwCAYAAAAvvfcmAAAABHNCSVQICAgIfAhkiAAAAAFzUkdCAK7OHOkAAARDSURBVHic7Zy/axRBFMe/c9kziYpefkIIguaHmsLOysYihY2CXUCMmjRBlKgplAQx2ESJECGQNlECSkARG638GxQsBI1YWAYsBAtBiMXd7V1ye7szezuz+y7fT3ObnZk339nJzHv3dvdUofPoNgghIsmlLYAQEh8uYEIEwwVMiGDUwsft0O/Ai6PH3KlpIuZmlwAAC49m0pZCAjg+fMo//vrtc6paGoEemBDBqKgs9N0PP4wMLo4OVIznWgAAuZaWSoWcV/wol+XzftHf37+M+gpj6eEl/3hm/kVidgkJRzntjR6YEMFwARMiGC/K5VeHxKbk29oBAO2HO/xzBzp6AACHevsAAIW+I37Zp/dvAAAqV9GkyvqUKn1U7Tmlc3+2fvqnyqHz+XNnavTMzL+sq3Vy4o5/vLr2VHuMqeE2UrNMUw3GKfTAhAhGFToHwh+lbGBzLCeqVK6yT6hSEqulnMTyPL/s7NQ9oMpzA4C3r6342Vr8zLdWysr1Xj+4WaW32Nfc7Qv+qcfL7wAA43NF+yvTU/EHlRn2itcSNs6G5Jo3pgcmRDBcwIQIxkIIHT+GOHi4t9ba7uSVUjVlT16t+uda24uhduv+Sqg91NUJABj0tgAA3//1+GWn+4dj600XYaGlT5Prdjw8emBCBKMKXYMO3ge2uy0VuvorPfm3mWo99eX7swCA5VvXreqJpvHroRK5pFnxhtSxE30d9MCECIYLmBDBRIbQKpWwwlKfoWabaJyZ7DekT2ty3I/T9XqhByZEMJHPQpvjMt1ue7dzuZsa9uXw9p45wuYlM5EZn8QiZE/h7VzztnYbCXYlaKy2KkuvLLspRaUx7NIDEyIYLmBCBBOdxAosznLoWt+eeU8BLRy/LpZ5Wwn8f4TXznI4m/7/Bz0wIYLxios+iV0piV03AR2JPCScfRv6w8z+WPSb2dGRSGSWhI0YtwbpgQkRDBcwIYLxou8nph2CpRmau9NtasN+4icbY89MeOugrQo4ioIemBDBlH4SMhseSi8xk5ZnMIwE/Opp6N278zI5ccM/Xl1bqa3dZPNCD0yIYLiACRGM6uw+UeeFflN3X0o6RDS7dnUaAPDs+XJD/STVJlyvC23x2qqG7nfbHper6x23jXm7rF5vemBCBKO6uk8a/C60G49k/Kqc8e4Y5+ZEAn0k6H0S0RNazbaewE41q2XkWgW10R5KMprogQkRjLfzT91dwfQmu50d0P7OqvsghXsdyTzIEV+H7gzZ0GFv3k1H5V7H7hJ6YEIEwwVMiGC8qARQGuHKTkk2+o/xSplWosxWKKibELMVAmrUi5izYAt25zYs57W+/tY/Hh+/WNfa2NgVAMDGxrqmQlsJOSaxCGk6VHfPSNVtpKS/ZJul1mPvsLq2DL2WbqJqaGgEALC5+UWrftDuazsp1bzzoterVr0U5iW4e3279MCECIYLmBDB/AcyUU8gDl7t1QAAAABJRU5ErkJggg==","iVBORw0KGgoAAAANSUhEUgAAAPAAAAAwCAYAAAAvvfcmAAAABHNCSVQICAgIfAhkiAAAAAFzUkdCAK7OHOkAAAR4SURBVHic7Z09aBRBFMffbDZeYoIed4lNGo3xI6CdlZ2kEEFQsAgoUWMlfgSNoCSiIoiCgqKSThIloAS0EGwtbG0sLAQ/EMFGbAQRBQUtdnduz1x2Z3ZnZvdd/r/m5mZn3ry5uXnv5c3uRVRra/8SAIAlXtEKAACygw0MAGOwgQFgjB9/c/b5x0UNro+sc6lP2zA9dZOIiK5emyxaFdCCjRu2yvLbd68L1SUP8MAAMEakZaFbeeUkro8MNoSLwD4ITzTqvI6g4AXO34veE9Hvn9+1xkri5uX9sjx56aExuQAkIxTamAMeGADGYAMDwBg/zeXHQ2JdPL+TiIgqPT2yrtKzioiIulfXiIiot94vr3169TLsGAu5/4ZlEb3GbE5Y9+vbF1kVhc67d25fpM/kpUdL6npk/LQsz87dUpxhgbiN1CzTVpNxCjwwAIwR1dpg8q2UOYyjCD2k8Bp2whNREit47Yglsbbs2kdERJ2VLlnXsSIo+2Fd/FpU92LudkzdYKwLZ/bIuiu3njXN5cfXz9knVRqWi9diNs9c6up3hgcGgDHYwAAwxkIInT2G6O6pLhLhRTYmCsebLgbXdpyYklW+DLm7ZV0Udnd2BXVPLp6MqRueVYtY4iwsj02fk3UzE0czz8sOzEJLSZvr7Xh68MAAMEZU6+sdPA9s1yz1rl7TGCny1C2Om6K6G4/vyUuV7sA7V1Y2PPZQPTjiWu9/lXUf/gTHXdsGNhrQOP/nIYx8pGXxhtCjGXU94IEBYAw2MACMSQ2hRSFhhaUxQ7HV2kCjSp5RN2xZFIYfON9IYt09dcyeQs4p2ZpaU8f9PF3vF3hgABgjqvWhFA+sLdJoMwdCCpSfYyyHx3v6MFuXRHF6Y+XTDHdiAbCs8Jv3vC3LyUEuBx3jUnnpy0uuaZn25g4PDABjsIEBYEzqA/2tL5c5dF1anpGEnOPHxUovy8D3I7l1mcPZ4r8f8MAAMMYPNr0Jq2TC6hrQw8hNwuWXoT7N8s9FvZsdPawdlerKyHA0CA8MAGOwgQFgjJ9+nlh0CFZkaO5Ob10Z9hM/5Zh7acJbB31Fi1Ia8MAAMCb852bl8FBqiZmiPINmJCCbF6Hv8l2XI+PHZXl2bmZx6zZbF3hgABiDDQwAY0Stb9MSjxPquvvod6eSWx0+NEFERPcf3Mk1jqk+yfq60C1bX5HrvNv2vFx93ln76Pcr6+cNDwwAY0S9b7PG70K78Ujaj8ppW8cshxMGxjD64LilOWdM8uR7vLFsuuWIBJSnYkYneGAAGOM3v1W1CrqH7HYsoH3LqnojhXs9zNzIkV0P1RWyoYe9ddedlXs9/r8CDwwAY7CBAWCMn5YAKiJcaVbJxvgZHilTSpTZCgVVE2K2QkCFdilr1lqC3bVNynnNzz+V5bGxvUtKGx09SERECwvzihraSsghiQVA2yH6+odjx0im/8jWS61ntrCqsjS9lmqiamhomIiI3r9/o9S+lfW1nZRq33VRG1WpXQHr0np4dbnwwAAwBhsYAMb8A1q0Vih7xOj0AAAAAElFTkSuQmCC","iVBORw0KGgoAAAANSUhEUgAAAPAAAAAwCAYAAAAvvfcmAAAABHNCSVQICAgIfAhkiAAAAAFzUkdCAK7OHOkAAASXSURBVHic7Z2/axRBFMff3O3lLhr0vCRWESSJxhQiCDZaiYWNgtgElKhJFVSCpjAmFsFGQcGfpE2UiJIyiJ0W/g0KgkZBsTKgFikiKrHYvblbd+92Zndmdufy/TSZzMy+eXOTme/j7e2GlSs71wkAYCW5tB0AAMQHGxgAi8EGBsBinLQdaFWmp+4QEdGNmxNpuwJC2L1rLy+///AmVV+SAAUGwGJYdBaaNWy58upToO7Wkd6gBVY7J1iOVQteW563/f29JuS0CHeun+LliZmnyuwC0JzG+0UHUGAALAYbGACLcZJIfli4XE8u54bHOadQG7BUIiKitvbNRERU6tjC275//UxERCxXf65UQ24WaGNe26/VH7yuGjofO3ow4M/EzLOGvo6OXOblufm7TeeVCcxGapppqckYBQoMgMWwcqW3eRJLweHoS2IFlLTW1rN3PxER5QtFXlcouoqd934W2kq8zSm6/d6+fF7nrmvv+uRJXjdze8k3l7Wf35JPKnU2impZNs9E7spfDAUGwGKwgQGwGA0hdPwYotDW7loISVTxJFZIOL7v+BCvy7e5YbVTrIXahWK7r+71/P06+zmf/Xq7vjqv3+rKl9jzU4tloSWnxf02PD0oMAAWw8qdfQaeB9Z7LLV3lHk5F6ao1fE9ZT98cYq3OV5SLEyxC6Va3aE9bnliaMwzH1Ts4elJXjc7PtbE4+SfB1PykWZFDeGHH3E/oMAAWAw2MAAWExlCs1TCCk1jemY7tm6vVfHkWL6uH6v/4ZbX3V/uvXhCRETFTbXwur+zQkREfc4Kr/v4p5uIiA70DEQ7ZJyMrak2d8zP0/R+gQIDYDGs3NkfocDSJpV2M2BEyv62rh2BtqpSn752ldc9vHQ+8Vgqu5tVI/Pros+c3FjJPMM3sQDYULBtPgXWdXKG2M2cAhucuwqrau4jhVneeHYDJlT7qm/uUGAALAYbGACLiX6gP7Q5y6FrY3tKEnKGHxfLvC0Ffx/Ne2c5nE3/7wMKDIDFOO6mV3EqqTh1lbw9ILmNFD4PWRvi08z+XMQv0+OHtlulsjZi3BqEAgNgMdjAAFiME/3dzbRDsDRDc3N+y9rQn/jJxtwzE94auJaFlKKAAgNgMd4/N8uGQoklZtJSBslIgHdPw9+Nuy6jIxd4eW5+Nti7xdYFCgyAxWADA2AxrNI10OBxQlm5Dz4EH8a5s+NERPTo8YNE46i6prm/JnyLd22yhxl0z8vU5x33Gvnrsvp5Q4EBsBjW2bVH4r3QZhRJ+rUk0qdjnJsTCsZQ+uC4pjnHTPIke5VM1nxLEAkIT0WNT1BgACzG8f8qeirI3mTXcwLqP1lFv0hh3g81X+SI74foCunwQ9+6y87KvB//t0CBAbAYbGAALMaJSgClEa74XdIxfoxHyoQSZbpCQdGEmK4QUKBfxJqFW9C7ts1yXgsLS7w8PHyiobWhoTNERLS4uCDooa6EHJJYALQcrKt7MMZbKSWTO8IHbcwTVtSWpGqJJqr6+weJiGh5+Z1Q/7DTV3dSqnXXRWxUoX4prEv48OJ2ocAAWAw2MAAW8w/T+FpyG/pGAQAAAABJRU5ErkJggg==","iVBORw0KGgoAAAANSUhEUgAAAPAAAAAwCAYAAAAvvfcmAAAABHNCSVQICAgIfAhkiAAAAAFzUkdCAK7OHOkAAASnSURBVHic7ZzLixNBEIerk9lkfUFe4kVFNKu7B9GLCHoVvCh4EFYUH+vNB+quIPiAxYOKCCqKePNBQPEkIt70r1BQdL14EEEQD+K6uBoPM9OZOJOke6a7Zzr5fZdM+lFdld7uqq3pGVaqrGoSAMBKcmkrAACIDxYwABaDBQyAxThpK9CvnDt7nYiILl+ZSlsVEMHakfX8+v2H16nqkgR4YAAshvXOQjNNIzPvo7WHNP/+USb++sW9/Hpq+pEyuQB0R9N66QA8MAAWgwUMgMU4pl0+y7l7Rt5x82f5oSKv+/1rtq0NEVHT04/5egbqfM3n537yMj903rF9S2jsqenHHfU6PDHJr+/dvyFrlnnMTptm+soYo8ADA2AxrFRZ3T2JpS2HFU5iLSzXiIgoXyjwMsfz0I5Xli+0PPZQcZiIiD6/C94GcOVdOrebl1y4+tQdy/s+9+O7cnvMMyheyzI7E6kr3xkeGACLwQIGwGI0hNDxY4h83jsYxloyePLKD7Xb6lxWbNzMy/ywOl8MhNoFt8zx6t68fB6QEZbLr4Njecmz2W9fYtunFstCS06f623YPHhgACyGlaprDDwPrHdbKgwvCowU4T097+0nzjbsHOd1flLM985EREPFBV5ZwIsPu2Wv7l6LkB8xprc3/vj6KULj5L8HU/KTZsUbQo92xPWABwbAYrCAAbCYniE0SyWs0HXz2f1YsLjEi3I8iZULNWQ5FirbNjlNFEiWERE5XngdLNs66l6f3nOkJcEX54114OwZXnfn5NGExsmQsTnVpo55O02vF3hgACyGlar1Hh5YWqTSZgaESMlfUlrm1gQ9Ns9hBZJYTff65osGLysudL1yvVohIqI1zlde93F+KRERbVo+Flc11R0SYH5e9ImTGyuZZjiJBcBAwcptHljXzhkhN3MeWI/t5drK8Eiep953vvU/8O1Tx6XkMjX3kaIkD57ckAjVuuqzHR4YAIvBAgbAYli5OhLjLHSWQ9fO8pQk5Aw/LpZ5WQr+Prq3znI4m/7fBzwwABbjuItexa6kYtdVkZAwb0saMsTNzL4t4t306KHtVqmsjBi3BuGBAbAYLGAALMbpfXYz7RAszdDcnN6yMvQnfrJhe2bCWwN9w6+q6A08MAAW47/DJmZ3tTuVWGImLc8gGQnw5mnoO7jzcnjiGL++d/9OuHWfzQs8MAAWgwUMgMWwSm1dh5NYsu7eSzr06Hbo4AkiInrw8FaicVT16a6vCd3i9U32MINuu0z93nH7yPfL6u8NDwyAxbBqbVTiLLQZjyT9WhLp3THOzQkFYyh9cFyTzTGTPMleJZM13RJEAsKmqNEJHhgAi3Hav4ruCrI32fXsgPp3VtGDFOb1UHOQI74eojOkQw998y5rlXk9/q+BBwbAYrCAAbAYp1cCKI1wpV0lHePHeKRMKFGmKxQUTYjpCgEF2vWYs2gJeue2W86r0XjGr/fv39VR2vj4ASIievKk0bFN++i6EnJIYgHQd7Da0rEYb6WUTO4Ib7Qxd1hRWZJeSzRRVa+773KemXkr1D5q99WdlOrfeREbVahdCvMSPby4XHhgACwGCxgAi/kH6d1exzd8rA0AAAAASUVORK5CYII=","iVBORw0KGgoAAAANSUhEUgAAAPAAAAAwCAYAAAAvvfcmAAAABHNCSVQICAgIfAhkiAAAAAFzUkdCAK7OHOkAAAS9SURBVHic7Z3PixRHFMe/Ndszs6LC7MwYclmQuOsPQsBcPJhrIJccxMtCwvpjj4qyLkTRoEsOJhDEQIghJ3+wYJCQQw456t8geFCiueQg4sKKKC7C6uQw3TXdO70zVd1V1V2z389lq6urXr03tVXv8bp6RjSaOzsghHhJpWgFCCHZ4QImxGO4gAnxmKBoBUaVC+evAgC+/2GhaFVICrunP5Hlfx4/KFSXPNADE+IxYngWWrjSxShXv/tKlhcWbxeqC9lMuF0v9MCEeAwXMCEeE5Q+RBZd/USop6jE9e2W379bkzVR6PzlFwf7RC0s/r7hMHPHz8jy9Rs/GVDcMiWfNj1Gyhin0AMT4jGi0fxocBKr4M1xLOg+6aoEte51rSbvBdU6AGD15QtZ1xHdPenHizOy7tzlP4CYF197+8aJ7nbZLF7LMztzqavfmR6YEI/hAibEYyyE0GZDHiEieWLdda+87YMPZV0UVge1uqwbC8vV+jgA4Omj+MmbSiSsJ7eSTJyFlQCAt69WDFmWF89CS8mI6+3YPHpgQjwmiHsee2QfoyPjg0543R8wvF5+HhspHEvE9qZ1j6Im9x+QtyKvPBb+BYBq6LGDeF1Yvv/3nwmZiXLCi3fHX115lmJV/s/czLSVxRtSjyTqetADE+IxXMCEeIxotHYNTGKJQsIKS2OGYmvjW2NV/SF3lBwTKWHyp4dnAQDVWi+8jkLt6nh/3b3frvTJSB8zSqb1mr9+/l9WS4dQsjm1po57O12vF3pgQjxGNFpTQzywtkijzRwI0ZK/dVszvNV/L0pcxft+fuaSrKnWtwAAgtBTR9cA8NnebuKsvqVXd+rQXCRY1h05/w0A4Nr8idy22MP9vNgTpzdWPs14EouQTYWYSHhgWztnitzSeWA7tm9v9A6ZiHWPmxKHUjrR21a9PfXXu923p6ZaTVm3K1gGAPy7tgMAcGDyY8MaO/wfKIvcPhGmdbVnOz0wIR7DBUyIx4iJ1nSGs9BlDl03lmckIefwdbGJ9mTYrdfv62/PAgB+mT+VR5Fceg3vajLxU+Zwttj/D9ADE+I3YqI93TGzK5nYdU0kJNzbUoQMdTPLb4t6Nzt6WHtUqisjw5t/9MCEeAwXMCEeEww/u1l0CFZkaO5Ob10Z9hM/5bC9NOGtg74ipTQMemBCPCb8cbNyeCi1xExRnkEzEpDNi9B3887L3PGTsnz9xrX+1iM2L/TAhHgMFzAhHiOa7T0bnMTSdffRAf3BrY4dPQ0AuHnr51zjmOozWF8XumXrK3I977Ztl6vPO2sf/X5l/bzpgQnxGNFq79U4C+3GI2l/LYn27pjl4YSBMYy+OG7J5oxJnnxfJVM23XJEAsqmmNGJHpgQjwmSl6q7gu5Ddjs7oP2dVfUghXs9zBzkyK6H6gzZ0MPevOta5V6P9XfogQnxGC5gQjxm6E+rFBGuJFWyMX6GV8qUEmW2QkHVhJitEFCh3ZA5S5dgd24H5byWlv6S5dnZQxtKm5k5AgC4c2dJUUNbCTkmsQgZOUR7x74M30qpmdxR3mgz7rCqsjS9lmqiampqHwDgyZOHSu3Tdl/bSanRnRe1UZXaFTAv6cOry6UHJsRjuIAJ8Zj/AftEZ4MRkV/HAAAAAElFTkSuQmCC","iVBORw0KGgoAAAANSUhEUgAAAPAAAAAwCAYAAAAvvfcmAAAABHNCSVQICAgIfAhkiAAAAAFzUkdCAK7OHOkAAATNSURBVHic7Z3PbxZFGMe/U/bt22Jj+rZvDReMwRYhwYOJ8SDc5cCBcCESqsLFg0ZCISFwQY3grSYSOIKmCaQXEg6EwB+hMRxMEA/GgyEaokElUtrXw87uO+37a3Z3Znaft9/Poe92dt5nnnmn83yfPt3dqsmpV1oghIhkpGwHCCH54QYmRDDcwIQIJirbgWHl3NlFAMDFLxfKdoV0Yefc6+nxg5/ul+pLEajAhAhGDa5Cq1C+OGXxsyPp8cL566X6QjYTYfcLFZgQwXADEyKYSGqK3IskdT7wztsd5xbO3+j5vuPHTqbHV6995ck7hwzVsg3VZIJCBSZEMGpyakf/Ipa04KjimLT46btp0+nPl5OTAIC11eeluOYWaQuTF2HzLORu9jdTgQkRDDcwIYLxkEKXm/JsieKLy0aiWrtttA4AiGqjAICnf/2ZnmvplFuZfo+ojjY1Evdbefq33wlYIyy1TBlyvwNPjwpMiGAiqBAhI1xYWltd06/P0rbVZysAgBWtthMvbUvPRTWtzlqlYSh2rW606X6/3v8ublCmOncqdlJM++/J4y5eFv883CxbVdSQfqzH3g8qMCGC4QYmRDADbydUpaQVBcZsdRyg1YqPWypOr//545Exkh5LbTGGT1Jio0kXsXa8uQ8AEI210+todAwAUNOv5vkfbt9s+5HYTfJf1Y6fiX3z8/738W+Zpm5PxdbUmzvh5xl6v1CBCRGMmpye7ftnpOzxJGS53Xe067RfH5vQp4wi1kZlNc6/ceho2pQodFQfj783VVy3RYaK37t0QXthxNlkLK3Y6+pm+tyTR79YzcUf4dfFn7lsYxXzjFdiEbKpUI11CuwrcnaxWzkF9jP3FyamuwyxQUXNNkPF95/5AgAQjY2nbbV6rNB7d8Wv9a1txa6Px8cf7n8vbZs/ewoAcOXEx5YeB/wZqIrdDhOuffU3dyowIYLhBiZEMKoxPZfjWugqp6697TkpyAW8XezFhr5izCyYJam2jr3JVWCm/bvf30lbXo1+BwD8/HwmbXtr+55Cfg1+q8vCT5XT2XJ/PkAFJkQ2qtGca7mJSi6irouCRPi5lGGj3zQbMy+nx0fOnQYAXD55wosf3m2ont8488Pbn0qz2shx5x8VmBDBcAMTIhg11dwZ4MHuRWxkTM2dFt3C+Z3VRv/fFGStWT8b2X8jkjv39lx5OyEhmwJ9N1I1FMou2palDHkzgTL83bzrcvzYR+nx1WuXO3sP2bpQgQkRDDcwIYJRU83XehSxssq9XdHhg/c/AQB88+3XhcZx9R63xaCQKXrIFNBdf/fFtzDpbFU/byowIYJR081dGa6FDqNImR9Lkjk65rn2xsEYTm8c9zTnnEWeYo+SqZpvBTIB66m48YkKTIhgNjzUzjYqKOOrfX977Pr7j6y2dzaF98PNHTz5/bBdIR9++Fv3rLMK78fGM1RgQgTDDUyIYAb+a5Uy0pX1LvkYP8ctZVaFMl+poG1BzFcKaNFvwJp1t+B3bfvVvJaWbqXH8/MHe1o7fDh+vtjy8pKlh74KcixiETJ0qObM7hxPpcxY3LEOtDkjrK2tjKplW6iand0NAHj48Eer/t2ir++i1PCui92oVv1KWJfuw9vbpQITIhhuYEIE8z+nVHJfisnU5QAAAABJRU5ErkJggg==","iVBORw0KGgoAAAANSUhEUgAAAPAAAAAwCAYAAAAvvfcmAAAABHNCSVQICAgIfAhkiAAAAAFzUkdCAK7OHOkAAAS9SURBVHic7Z3PaxRJFMdfJT0zUVCcyeSgh6Br4upBvAQE/QMU8eDNHxA1XjyIu2v2pLC4uSiIRBD0mCgBxZseRPwj9OJBUPewKMqy60EUFfNj9lA9NT3pnp6qnqrqfpPv5zKd6qpXr7qm6vvm2d2KTbWtDQIAsGQgbwcAANnBAgaAMVjAADAmyNuBfuXSxVkiIrpydTpvV0ACO8Z3q+NXr1/k6ksvQIEBYIzonoUWvnyxyuzMCXU8fflerr6AtYTf9QIFBoAxWMAAMCbgGiJ3ohk6Hz6wL3Zu+vL9ju3OTF1Qx3PzNxx5Z5G+mra+GoxXoMAAMEZsqv2UnsRitzlKh2dnjquSNOXlC7uJyQizcfbkrnljKDAAjMECBoAxDkJobiGP3MNExG8x0DyOlIX1lpd+eHawE8yus6LP/fY8PCgwAIwJSPjYMoqy68b9GByUt4MPBKVWWblMRERBqRIr+/zfv6GliK1QsdtVXO6Ni9++aPlhip1pK+685AM/P6DAADAGCxgAxnR9nFDkElY46jPBbGNlmYiIln+0cnkri4tERLQkvkbaysa1LaNERBSUo+G1PC5VImVh+P32xfOYDaFC7sj+mZBM+/75Y6Zhdqdgc+rMHf/j9L1eoMAAMMbBvdA+0+29G2ko4V1JKIvb//T+XXgqqp7Nj3gSa9vEflUWDA3Jz7L8LEVUvHluMDxHRPTsobyDTLT1Far3YFOxKXbu68cPCSP1qQyu+7JsP9Vcsa8bFBgAxojq8FjkRg5Xu02C3YIosBtbLSpDGyJdhOq56jN6biCyp04cmyIioqDSUuVSU8Ur6+Tfkd/dzbIn1//s2CcRUWNV2Zd//o547PE7UBS7MRM5RaUZ7EKBAWAMFjAAjBHV4fEM90IXOXTtbM+8J9uhv1nj9RtqYat4cqy597ZH4bLs0B/XVFk5DL/37WyF4ZX18riyTobcZw+eVOcmL/5ORES3fz3fw5DMxpleu8jhbL7fD4ICA8AbUa2PN+zsSjZ2XRsJCf9jycNG2jA3VjdH6iX8c5NScVn69PljdWp7IO/1/mtpRJXtHd1j7HmCxxaaubmmViIzGzYyPPkHBQaAMVjAADBG1Oo7PLzYvRcbhqG51aSbP79NbaT/UjDruzoyqo5PXJJJrFsXfjOy0Uv/aTbMfxHx+r62tVRN8TghAGuCUIGLoVB6u21eqpg1EsjD37U7L2emzqnjuflb8dp9Ni9QYAAYgwUMAGNErf5zhySWqdzrJR1On/qFiIju3L3ZUz+22thMBvkN0X2GgPbq273eWduYtyvq9YYCA8AYMVzfaXAvtB9FMn4tifHumOXeGwt9WFQfK/6kVnPtT2KnmtUKcq2S2mgPxY5PUGAAGLPqpXa6u4Iwqu1Kud3vrLpPNvn3w84TPNn90J0hF364m3fTUfn3Y/UZKDAAjMECBoAxXf9rlTzClXaXXPSf4ZEyrUSZq1BQNyHmKgTUqNdlzpItuJ3btJzXwsIjdTw5eaSjtaNH5csOHjxY0PTQVUIOSSwA+g5RH9mV4a2Uhskd7Y024w6ra8tQtXQTVWNju4iI6M2bl1r1k3Zf10mp/p0XvV616uUwL8nd69uFAgPAGCxgABjzP78ccE2+4uKsAAAAAElFTkSuQmCC","iVBORw0KGgoAAAANSUhEUgAAAPAAAAAwCAYAAAAvvfcmAAAABHNCSVQICAgIfAhkiAAAAAFzUkdCAK7OHOkAAAS9SURBVHic7Z09aBRBFMff7O3dJUjEXM5CCxFNoiks7FRsrESwsBOFRE0lCqLXKYikUQQ5RdAyUQKKWImF2tgKFjYWgh9ooyKSQgMRTeJZ7N7uXG5vM7s3M7vv/P+K3GR25r03O5l5797NXsS6yuYGAQBY4mRtAAAgPVjAADAGCxgAxrhZG9CrXDhfJyKiy1dqWZsCIhgd2RGU3757nakt3QAPDABjxOpZaGHLFq3Up44G5dqle5naAv4n7K4XeGAAGIMFDABjXK4hcieaofPB/XvartUu3e/Yb/LEuaA8PXPdkHUa6alp66nBWAUeGADGiHWVLfFJLHabo2dwfepIUBPnefnCbmJSwmycXZmbvDM8MACMwQIGgDEGQmhmIQ87e5vAbrso2m15ePDAADDGJWFjy8jLrqvBDv9+CUmWcJplqU54e+Py0h8jduiZth6aFy3wswMeGADGYAEDwJhVHycUmYQVhnTGilXTWXC9W+a4xbCuVCIiIrdYDuuKXt383HdJg6/DaYbh4f4pHCdo1WTx17ySTcnJ2ZwaM8f+OG2vF3hgABhj4Cy0zXS76d2uXf7f5b/+a5icWv6zSEREi2JB6ur1Hdy4KahyS56HbnrsYrkvuFbwvbdbCus+vnrhiXIkTx14caf1dyJq+MXfP+eUxmIO+/NiTly+7xs8MACMcVvXvKndhoNcNVmN4NhLQ6rrfBbmx5fPkgqnRVXrR1HtHnVk7z6iFV656HvxYp9XV5CuuWXv2suHs5JO//22I+kKDPBeF+a+ShZzmCvTcjOKSlPIhQcGgDFYwAAwRgwOjaQ4C20/dNUhL7mmiB4WHxcr9w94vaRjV2HZ23sd6VrDL++eOBnUuX6izJUSZkU/1HbL/URE9OTalGSiH3KLcG9vBHXtdsx/+9T1OONb5zmczfbvg+CBAeCNGKyONPTsSjp2XX1nlbsUknsZccNcMzAUtnMKEX1bD5IcuHg1uFbyPfWesfBQSrnf89R9/aEXL/lJtOfPXhIR0e2zZ1KPRb2bmXuqJTLTISPFk3/wwAAwBgsYAMaISnXUwhe7dyMjYWiuNelmz+6kMuLfKSTTvXZwQ4Tc+HPaT189JiKira531vvD0vrg2q5NOxPpj6aZOEvXT4du233DseJxQgD+C3wPnA8PpbbbZuUV00YCWdhrb15O1W8QEdHt2rnOjVLoTNt38sTpoDw9c6u9dY/NCzwwAIzBAgaAMaJS3dYhiZXU3aslHY4f8z4vvHP3Zld6dPXRmQyyG6LbDAH1tdd7v9P2Sd4vr/cbHhgAxoih6vYEZ6HteKTEX0uSeHdMc/ZGgw6N3keLPbHNTNsTqVSxWU7uVVQf5aHosQkeGADGrPhSO9VdQUg/1duro9be/M4a817OkFzV9nqe4Elvh+oMmbDD3LwnHZV9O1ZegQcGgDFYwAAwZtV/rZJFuNJqkgn9KR4pU0qUmQoFVRNipkJAhXarzFm0BLNzG5fzmp19FJTHxw91lHb48AQRET14MNuxTat2Uwk5JLEA6DlEdf2Y9DGS7jfZyVLrqXdYVVkJvZZqomp4eIyIiN6/f6PUPmr3NZ2U6t15UdOq1C6DeYlWry4XHhgAxmABA8CYf1aCcgV8Xv5aAAAAAElFTkSuQmCC","iVBORw0KGgoAAAANSUhEUgAAAPAAAAAwCAYAAAAvvfcmAAAABHNCSVQICAgIfAhkiAAAAAFzUkdCAK7OHOkAAASqSURBVHic7Z09aBRBFMff3G2Si2LQy1lYKSbGpLCyUTsrLUTsRCFq0ggKEpNKLUIQtDKCIOkSJaIEK0UQGws7BSsLQSMEwQ8Qgygq8ZKcxX7N5fb2Zvdmdvdd/r8iN5mdefNmJzP/d7MfEZuLOyoEAGBJLm0HAADxwQQGgDGYwAAwxkrbgVbl8qVJIiK6dn00bVdAAH279njpd+/fpOpLM0CBAWCMaLwLLZLyRSuTEye99Oj4/VR9AeuJZOcLFBgAxmACA8AYi2uIXA83dD5y6EDNsdHxB3XrDQ9d9NLTMzcNeaeRlhq2lupMokCBAWCM2FzcGb6JxW5xtB2enDjh5YQpL1/YDUxMmPWzKXejV4YCA8AYTGAAGGMghGYW8rDz1wV+J4ui3wl3DwoMAGMsEkksGVlZdVvHDz3D1jrnQw/8/IACA8AYTGAAGNPwcUKRSlhhqM1Qs6ba9O2651Lk3LycVMxOV6Tyq+UlMz5lbUyNuZN8P5OeL1BgABhj4F7oJLfbTa92zdvP5/0gJ2e12Xnt7UREZLV1+OWctNXu5/348smpGKDi+ZyXs9bd8p9fRvqiTvbHRd1cts8bFBgAxljVc97UasPBrhkfV1cqUrpMREQr/5aJiKgs/krNO8oq+VHa0UNERHlJlds6XKUuOJ/+MavDzpt/+cI3W3Hs5QLWaqfNpZ/f5cw43VSAk92UotIYdqHAADAGExgAxjTexAo8nOXQtb696C0F1IhspPZW80ql4nyG11z8uFDTpn8pKl/1u1yu/+BhL8sNsduc8JqkkNwNuV89vCfZWHupS2oj4JLY78XPAZ5HO0nhpbMczur4+2iuMhQYAMaILaVdFT2rko5VV4MfWm4Szr6NsG4WNnRJFnI1FYSoVtR9g2e9Y1bBVexOP89TbCnPUe8n1684tiQtcFVcDg6EHTH8+rpQ3/EgRN1fYlJrQ0tkpsNGjCf/oMAAMAYTGADGiGKpL4EXuzdjI2JornXTLTm/o9oI/6YQre2Nm7r9moH3abvXqOUw2f44etV+g+eBAX+TrKPTThc6/bz2gp1+/uyVlzc1MtKwD9G/EfH6e62q6VXF44QArAscBc6GQqmttmmpYtxIIA1/kxuXruI2p5ak2J6K+xWfvn5MREQ91jcv78PyViIi2r99rzZ/h4fOe+npmdu1pVtsXKDAADAGExgAxohiaXedTayocq+26XDm9AUiIrpz91ZT7eiqo3MzKNkQPckQUF/5c5M3vPTU2FiT7cStE71eVs83FBgAxojuUn+E90Ino0iRX0sSeXWMc++NhjY0qr0Wf0KLmfYnsFHFYhk5V0F1lLuixycoMACMWfNSO9VVQUg/1curo1be/Moa8t3ZkF3V8nqe4Invh+oImfDD3LhH7VXyfqw9AgUGgDGYwAAwpuG/VkkjXKl2yUT7MR4pU9ooMxUKqm6ImQoBFco1GLNgC2bHNmzPa3b2kZceHDxW19rx46eIiGhublbRQ1MbctjEAqDlEKWtA9JlJN1fsqNtrcdeYVVtRVQt1Y2q3t4BIiKan3+rVD5o9TW9KdW646LWqlK5FMYluHl1u1BgABiDCQwAY/4Dp3lvs1oTqkAAAAAASUVORK5CYII=","iVBORw0KGgoAAAANSUhEUgAAAPAAAAAwCAYAAAAvvfcmAAAABHNCSVQICAgIfAhkiAAAAAFzUkdCAK7OHOkAAASTSURBVHic7Z2/axRBFMff3F3uLiLm1wWxUjSJSWFlZWzs0ijYRcWoCVgpapJGBQlBMN0JgmhjogQiKcV/QQRrC0EjCIKN2iiGkEtyFvvj5nK7e7N7M7v7Lt9Pkd3Mj/fe3GTmvXv7I6K790iVAAAsySRtAAAgOljAADAGCxgAxuSSNqBduX+vTEREjxZmkjYFeDA0eMI9//zlY6K2tAI8MACMEc2z0CIuW7RSnr/kns/MrSRqC9hLxLte4IEBYAwWMACMyXENkf1wQuezY6MNdTNzr337TU1Ou+eLS48NWaeRtpq2thpMrMADA8AY0d17NDiJxW5ztAwuz190S4I8L1/YTUxEmI2zJXPDd4YHBoAxWMAAMMZACM0s5GFnrwPsjhdFu2MeHjwwAIzJkYhjy0jLrts+duiZtvb5PPTAzw54YAAYgwUMAGOaPk4oEgkrDOkMFJuSccqxcdXU245SMlaFKmM6jWnEwwwAAEUM3AsdZ7rd9G4X525q6cpma0HRzvaOVZMRDe1Extp7q5LHdnb/7cqGr/x4YDYvqYnMcCcWAHuKXP2aN7XbcJCbDhsdr0tElCsUiYgom8/XyjoK1jHvHKU6u+zX92+S9nqPXWeTfais/41srzqc5CYUlUaQCw8MAGOwgAFgTPMklmd1mkNXf3nhNXld5gktJHLn7c1NIiLaqVTcsi2xbovK2BIlmXZC6+DAsFuUK1phuBN6kxx+F6zj2od3NRFVW55H4ky+xCVs/Rt/frY8zuDWaQ5nk/37IHhgAHgjekqDVT27ko5dV4MdWm4STr+MoGHm8kVJgu2ppSSW2JXEGjoz5tZ12IkzxzsTEWVteR15yYvb7d6vvGiUX/X32P9+//A33Avh+0tEGmVoicx0yIjw5B88MACMwQIGgDGitzQUw4vdW5ERMjTXmnSLz+6wMoK/KYTTXdx3QOrpH/6Sx11fp6/fJJJCapJCeLnMCc3fLjyQ5NbrEnU6s0REdPnubbfs+XTtzaH+8Pp7revpdsXjhADsCWwPnA4PpZZ/SsorRo0EkrA3vnnZ31Wyz6QkluNRPS5xnXtYdotGh62kWLHT8s6FzprHPtbXYx1ztctUX7f6iYjo1OGTvvZOTd5wzxeXngaMpT3mBR4YAMZgAQPAGNFbOu6TxArr7p1ERHCra1dvERHRy1dPWtKjq4/OZFC8IXqcIaC+9l19h6RWzoMWTvvGMPzC3Ttu2bPZWQ22ReuX1s8bHhgAxoi+0nCI90LH45FCv5Yk9O4Y5d4bDTo0enst9gQ2M22Pp1LFZin5rLz6KA9Fj03wwAAwZtdL7VR3BSH9VG+vjlp78ztrwHdnQ3JV2+t5gie6HaozZMIOc/MedlTx27G7Bh4YAMZgAQPAmKb/WiWJcKXeJBP6w4akqokyU6GgakLMVAio0K7JnHlLMDu3QTmv5eU37vnExHlfaePjV4iIaHV1WdFCUwk5JLEAaDtEqX9Euoyk+0t2uNR65B1WVVZIr6WaqBoYGCEiorW1T0rtvXZf00mp9p0XNa1K7RKYF2/16nLhgQFgDBYwAIz5D98tZxOJFD3sAAAAAElFTkSuQmCC","iVBORw0KGgoAAAANSUhEUgAAAPAAAAAwCAYAAAAvvfcmAAAABHNCSVQICAgIfAhkiAAAAAFzUkdCAK7OHOkAAASxSURBVHic7Z2/axRBFMffXPYSMQZiPK1DSKIiNtqpjZWNoiAoivFXaSEYQVCQEPBHoUQQa38QUSwsxNY/wEK0sBBUUAsFGyMElBiTs9jdub3c7uzM7szuvfX7abKZH2/e3GTm++7d7kUMDg03CQDAklrZDgAAsoMNDABjsIEBYIxXtgNV5dLFGSIiunZ9smxXQAzjY1vl9fsPb0v1JQ9QYAAYI9Kz0KIoX6wyM31UXk9OPSrVF/A/Uex+gQIDwBhsYAAY43ENkZMIQ+e9e3Z01E1OPU7sd/rUOXl9994tR95ZpFLLVqnJFAoUGADGiMGhEXUSi93h6Ds8M31ElqiUly/sFiYjzOaZy13zzlBgABiDDQwAYxyE0MxCHnb+hsDvYtH0u+DpQYEBYIxHoogjo1tO3er4YWfZqvN62IGfH1BgABiDDQwAY1IfJxSlhBWOxlSardA8u3JcxZjO3Cl+nkXvFygwAIxxcC90kel216ddkaep4Vhh80g2Kzz9m83l/PZzwWxduiYyw51YAPxXeO173tVpw8EuBx+jVn27tVqPLKt5dSIiWlpcbLWTSl3r6NsMKpcXF5z7y8tuSVFpBrtQYAAYgw0MAGPSk1ix1d0cuibbMx8ppkfBj4ul2Wout25lX/rjh869/f2yrCcIq3vq9UhZr/+z1//589vXltlaLbAe8TUItYXoLFv8PZ/om9lMstWa4/hvF48TAgB08fxNb+NUsnHqWvDDyk3C3W8jfpq+Gv/9/UuW/BUxihpeB3WN4RFZE6qz19vXKguU2qtHy3xF//TqZYevcqy2If1k28L8j8Q5xSISf8lIpw0rkZkNGxme/IMCA8AYbGAAGOOl37tZdjhZZmhenN+mNlTW22/E8n9RfWvD3JfPEcNBwipytsvkVfSur+B6bOduIiLygjCbiKgnCL/bwvC6X//m+dOVQ8nZiFpET4LwPqowv+a+K2bRbisf5ay7iLlKAwoMAGPEUGO82S0KpZd/KksVDSOBFepSxJj5+8X3Va3LqtUD/kWzU7Gb0U+dArvbDh2TZWFSLFRqr0+dOHtx50ZgLKrU7R9xXbh1U1ZNHWt9M2nnXKqxLlBgABiDDQwAY8RQY2NCfsNU7sNQRt3q5ImzRER0/8HtXOPY6qP2twjfsvUVuT7vdj2v5Pb9A2tbrVYkx0Q0NA7/niIl529fJiKieiTU7lvlX2/fMk5ERMPenKx7/XWJiIgO7tpv5GMc3fp6Q4EBYIxY19hk8L3QxSiS8deSGJ+OWe69sTCGRbW34o+ymWt/YgdVsmbtBr+1aD1CKUU8sLHvzGlZ9/DK1Yy+5YjytF9mOz5BgQFgzAoF1lWNzvcnKcOYuqXZyuzUs+mH0GwX3yy/H2oLuvazRwm6K5TZD0Uzd4pqOitXUZb+DTxQYAAYgw0MAGNS/7VKGeFKu0suxjcNSXUTZa4SP2ZvbfStWQwtU9Ys3oLbtVW9Y5mdfSavJyYOJFo7fPg4ERE9eTKr6aGrt1NIYgFQOURj/WZ1Eiu+m2aNiySTrn7kVy3dRNXo6GYiIvr48Z1W+7jT11lSKramSuuiN6pWuxLWJX54fbtQYAAYgw0MAGP+AXb3a3V8wtL7AAAAAElFTkSuQmCC","iVBORw0KGgoAAAANSUhEUgAAAPAAAAAwCAYAAAAvvfcmAAAABHNCSVQICAgIfAhkiAAAAAFzUkdCAK7OHOkAAASjSURBVHic7Z25ixRBFMa/mu51PVAWD0QjERUFzUUNRAMVvAJBXPDOBRcMNFkE0cgVDA08WA8M/QM0UjAxEhR1TYw8A108d2fHoHu6e3dqeqp7qrr7zX6/ZHrreO9V11S9N69rdtTA4lUNEEJEUivbAEJIfriACREMFzAhgvHLNqBXuXB+BABw+cpQ2aYQDevWboqu3757Waot3UAPTIhgVOcstCrKFquMXByMroeG75dqC5lNFLte6IEJEQwXMCGC8aWGyO1ohs57d21pqRsaftC236mTZ6Prm7euObLOIj01bT01mEKhByZEMGpg8er0JJa4zTEweOTikagkzfPKRdzE5ETYOLsyN3tnemBCBMMFTIhgHITQwkIecfY2od3FYmh3wcOjByZEMD5UEVtGVXbd3rHDzrT1zv2wgzw76IEJEQwXMCGC6fh1QlVKWOFIZ6rYHhpnJfWm6HRmTvHjLHq90AMTIhgHZ6GLTLe73u2K3E0z6qr04z1h81KZyIwnsQiZVfjT17yr3UaCXAk2JqVakNt8FtVInuWRdR/cyC0pKs0hlx6YEMFwARMimM5JLG11lUPX9vKya9L0KPjrYi5k1WrBvq08DwAwNTnVIlZNO+oVFSZKgut6/V/XtqW3rnI4W/77gx6YEMH4waK3sSvZ2HUtJma6E1J5GebDbG0Y5azqgef1+/ujOs8PzvbUavEZn5rfF756cZkX1I9//dJiUHSVNFIFvqL+97ep4Rrz3dxTK5GZDRk5Hg3SAxMiGC5gQgTjd36eWHY4WWZoXpzdWWVYSfyEofTUv4m4aCK8Vq17+/T3SnA9sGIlAMDz4pBbhSF3sqzWF5R9HnubEKGSLzMIE221uHLi17jBoGS9X/U9+XVCQmYF4RZZDQ9llpgpyytmjATiTE5hOvP2ayROYjUazb7xo6XowJam7/injy06lW4iw7KV6zfGRWHCrOmpm146WeYlyt4/fzZTVeyDQvmDg6ejmts3rrYzQ8S8dOqrFD0wIaLhAiZEMCknsbK6+7SERMyJ42cAALfvXO9Kj60+6fYWYVu+vtow1ZGutPb1yclM7T+9eR23ao4hetH4k8Q4127bDgDw/ESo3TcnaBaG3K++f4vq+hctabUmSpzFurbs2wMAeHL3blu7q3K/Z0IPTIhg1JKl6zP8X+hiPFLmr8pl3h3znL2xoMOit7diT2oz1/ZolaYyd/5CAEAjLWGW+PvAqUNA4nQZAPhzAu+9Y+fWqGy5/xMA8PTFBwDA5XOX8o/B+DbbmT96YEIEM8MDm3oN1b5KryarWYatsu16Nu1Qhu30zbq3w8pBji6iBNMZym1HSjNT7zVvwUDQftqZ7OZ7Ny7bvH83AODxPbMfwUu9C1aiLPMDPPTAhAiGC5gQwXT8aRVnyRLjRzsu9GcNSU0TZa4SP9k+2phLsxjidpgzvQS3c/vn54+23UZHH0XXR48eDJpp5vjw4WMAgIcPRw0tdPVxikksQnoOtXTZhvQklr6bYY2LJJOp/+jea5kmqtas2QAAGBt7bdRet/s6S0ppa3ppXsy0GrUrYV706s3l0gMTIhguYEIE8x+GFXH7I26x6AAAAABJRU5ErkJggg==","iVBORw0KGgoAAAANSUhEUgAAAPAAAAAwCAYAAAAvvfcmAAAABHNCSVQICAgIfAhkiAAAAAFzUkdCAK7OHOkAAAReSURBVHic7Zw9b9RAEIZnbRNAAhLlggRUQMJHikRpEAh+AA0FgopICR8VFRLpoInSQBcEPQQUCWiIRAX/ICBRIAEKgkhBlEGIAhRBcrmjONvn5PbstW937XHep+BW9nh29pbddzK2T/T0HqwTAIAlTt4BAACygwUMAGOwgAFgjJd3AGXl9q1pIiK6c3ci71CAhKNHhsL2l68fco2lE6DAADBGJFehha1YtDI9NRq2Jyaf5hoL2ErYXS9QYAAYgwUMAGM8rilyO4LU+dzZ0y3nJiaftb3u2tWbYfvRzD1D0WmkVNNWqsFYBQoMAGNET+/h+CIWu82xEfD01KXwSJzy8oXdxGSE2Tg7Cjf9xVBgABiDBQwAYwyk0MxSHnbxBiBuuyjGbXl4UGAAGOORsLFlFGXXLU8ceqatPN+HHvjFAQUGgDFYwAAwJvF1QpFLWmGoz1i3JRpnIfuN6dNYOPbHaXu9QIEBYIyBZ6FtlttN73Y2d9OUfRX69h6zeSlMZoYnsQDYUngb17yp3YaDXw4xRr3yipeX35yy0gx+ocAAMAYLGADGJBexpKeLnLq295e+J8kVll8XK5Qv6eNfskfp08UWb13kdDb//x9QYAAY4zUWvY5dSceuqyEOLQ8JF9+H+jB1PHft+J9NX8JxiYiotr6u1GXgQ2of23mC49S0+tCSmenwkeHWIBQYAMZgAQPAGC/5fmLe6WSeqbm9uNP6MF/4ifjw61T1eqRgVW+kwq7X1bB2mvaO6/nHmvoQpNCrK39i4hQt7ajfWnU1XdyZyWfehaSVBBQYAMb4byMVQ6HUCjN5qWLKTCA0zyNee/NSX1/zP5taUFurtr1ux+7usO34Ci0CxZYUyaIq/vvHsiREX6n9z/Hx6+GZmYf3Y8ZSjnmBAgPAGCxgABgjevuOtflVyrRy76cyCZdduXyDiIgeP3nQUT+6romP10Zs2a4VHd3vNj2u9vau50qsRdgKqEt8dO/b37Bymj6E22iH6Xjk3M/v33wj2b1f6c1qIiKq/l2RnCrm9w0FBoAxotJ3PMXvQttRpNSvyqXeHbM8e6OhD41qryWeWDPT8Ug7jcXd1pVoH1XKyqF+IiJyIqrsuK3FseBYZVfj2Md3n6T+AvpHhomI6PP8fOsYlL9mPfMHBQaAMZt+1E51VxCRf9Xt1VGzN6ZCCvZC0c5UHHoe5Mgeh+oM6YyjVvVvT8XYR9PJX0tLvvtWnZL5WPbVdvjUSHgs+Jv95JkT4bE97j8iInp/oBIee/3ilcIIOv8+Np+BAgPAGCxgABgjKnsHY4tY5tJU1Vs7JvrP8EqZUqHMVOFHtSCWNrHVmOImzJncg9m5javHzc6+DNtjY+c3nOvavjNsX7g4SkREc3PPw2P9I0NERLTw5q2kd1PFQhSxACgdom+DAuv+IztdaT3zDqvqK6VqqRaqBgYGiYhocXFByV62+5ouSpV3XtR6VbLLYV7k3av7hQIDwBgsYAAY8x946WiYWim87wAAAABJRU5ErkJggg==","iVBORw0KGgoAAAANSUhEUgAAAPAAAAAwCAYAAAAvvfcmAAAABHNCSVQICAgIfAhkiAAAAAFzUkdCAK7OHOkAAAQHSURBVHic7Z2/b9NAFMffJSaooqhRCarEhFD50YF/gH+AhYGpEkgVLSMDEt1gqbrAViTE3IKKQOrWv4UBCTqjLnSgoKKAE4Y0jhOfz3fO/fBzv5/JxO/evcv57vv6bAfRnr/aJwAASxqhAwAAlAcLGADGYAEDwJgodAB15cXzLSIievlqPXQoQMKN67eT46/fPgeNZRqgwAAwRhRXoYWvWKyytfkwOV7f+Bg0FnCW8LteoMAAMAYLGADGRFxT5DyGqfO9u3cy59Y3PuW2e7z2LDne3nntKDqL1GraajUYr0CBAWCMaM9fUxex2G2Og4C3Nh8kn6iUly/sJqYkzMY5VbjmjaHAADAGCxgAxjhIoZmlPOziHYK4/aIZt+fhQYEBYExEwseWUZVdtz5x2Jm2+nwfduAXBxQYAMZgAQPAmMLXCUWQtMJRn0q3NRpnJftV9OksHP/j9L1eoMAAMMbBs9A+y+2udzufu6lhX5W+vcdsXiqTmeFJLADOFNH4mne123DwyyHGtFde8fLyGygrLeEXCgwAY7CAAWBMcRFLerrKqWu+P/OeJC08vy5WeV8Wrg+1dZXT2fDXBxQYAMZEg0VvY1eysetaiMPKQ8LV96E/zOqPRb+ZmzisZGY2fJS4NQgFBoAxWMAAMCYqvp8YOgULmZr7i9vUh/vCz/RjF5I8v9+X/H6E9O8BkT0la5vTbjrCzLuQHBUBBQaAMadvI1VDofQKM6FU0TATSMxDxFvdeWk0m5IWItPRSL1Hn8XxP0mv4xq0tvokOd7eeZu1r9m8QIEBYAwWMACMEfOdmzmVAVO5lxQdJKw+ekpERO/ev5mqH1tt1PH6iK1cW1mByFVfNu1VYQuh1hPRjE7t0k4mCmapc3G3q+os91S/15OYV/P7hgIDwBhxqXPL4Heh/SiS8atyxrtjmWdvLPRhUe2txKM0cx2PtFO1VSNb2FL5aLZaRETUSCt7ItT5Kt49Ocl6L7jGenEvPzRptHbmDwoMAGMmftROd1cQRtaulNuZCmnYC007V3HYeZCjfBy6M2Q1jv7QWs++3x3cdoqLvq2JrKM1Myuxyd7iajVH+vf7+FfaxRgX5tpERHR8dKQVt8kDPFBgABiDBQwAYwr/axV3aarurQYX/ZumpLqFMleFH92CmGliazHFLZgzuQfHczssz4psnXZ3dz85Xlm5P9Yg/jMqYi0vrxAR0d7eh4yPv6lrYnbu4qCr04LZwpWF5Nw5ERMR0dHM+eSzw++HBmPKt4MCA8AY0bm8lNqeLKin7F/aG63ZDmtcyDFULd1C1eLiEhERHRx80bKX3apxXZSq77zo9aplN8W8pJ/xnmS2PShi/fyhLmKNutcfCxQYAMZgAQPAmP/qxFp6uswCewAAAABJRU5ErkJggg=="],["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"]];let tiles=stars[0];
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
