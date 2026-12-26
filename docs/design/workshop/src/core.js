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
