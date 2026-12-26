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
