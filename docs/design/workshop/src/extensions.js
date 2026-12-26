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
