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
