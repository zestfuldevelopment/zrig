// One regression seeded per case. The unmodified workshop source is the reference solution.
module.exports=[
 ['files','Include every attachment in the token budget','n+f.tokens','f.tokens','attachmentTokens([{tokens:8},{tokens:5}])===13'],
 ['files','Recognise uppercase PDF attachments',String.raw`/\.pdf$/i`,String.raw`/\.pdf$/`,"fileKind('Report.PDF')==='pdf'"],
 ['files','Keep WebP previews in the image path','gif|webp','gif',"fileKind('shot.webp')==='image'"],
 ['files','Render a one-line file reference without a duplicate end line','range[0]===range[1]','false',"fileLabel('x.rs',[7,7])==='x.rs:7'"],
 ['files','Return the final directory name with a trailing slash',String.raw`path.replace(/\/$/,'').split`,'path.split',"fileName('code/test/')==='test'"],
 ['composer','Count pasted Windows line endings once',String.raw`/\r\n|\r|\n/`,String.raw`/\r|\n/`,String.raw`pasteLines('one\r\ntwo')===2`],
 ['composer','Keep a 500-character paste unfolded','text.length>500','text.length>=500',"!folding('x'.repeat(500))&&folding('x'.repeat(501))"],
 ['composer','Clear stale undo history when replacing a draft','folds,undos:[],redos:[]','folds,redos:[]',"(()=>{const v={undos:[1]};setDraft(v,'fresh');return v.undos.length===0})()"],
 ['composer','Round partial token estimates up','Math.ceil(text.length/4)','Math.floor(text.length/4)',"estimated('abcde')===2"],
 ['config','Accept the configured numeric lower bound','val>=d.values[0]','val>d.values[0]',"prefParse({base:1,values:[1,4]},1)===1"],
 ['config','Reject fractional values for integer controls','Number.isSafeInteger(val)','Number.isFinite(val)',"prefParse({base:1,values:[1,4]},1.5)===undefined"],
 ['config','Round-trip the Ask first configuration alias',"v==='Ask first'?'ask'","v==='Ask first'?'ask-first'","prefToken('Ask first')==='ask'"],
 ['execution','Interpret a tenth of a dollar as ten cents',".padEnd(2,'0')",".padStart(2,'0')","exAmount('1.5usd')===150"],
 ['execution','Convert CLI hour deadlines to minutes',"?60:1","?1:1","exFlag('--deadline','2h')==='execution.minutes=120'"],
 ['execution','Reject a deadline exceeding seven days','n<=10080','n<=100800',"exFlag('--deadline','169h')===false"],
 ['allocation','Return unused allocation after settlement','available+=amount-actual','available+=0',"(()=>{const b=allocationOwner(20);b.reserve('x',20);b.settle('x',6);return b.snapshot().available===14})()"],
 ['allocation','Prevent duplicate reservation with a different amount','reservations.get(id)===amount','true',"(()=>{const b=allocationOwner(20);b.reserve('x',12);return !b.reserve('x',13)})()"],
 ['allocation','Make repeated settlement idempotent','completed.get(id)===actual','false',"(()=>{const b=allocationOwner(20);b.reserve('x',10);return b.settle('x',7)&&b.settle('x',7)&&b.snapshot().spent===7})()"],
 ['context','Prevent a restored context from aliasing the old snapshot','JSON.parse(JSON.stringify(x))','x',"(()=>{const a={b:[1]};cxCopy(a).b.push(2);return a.b.length===1})()"],
 ['control','Show seconds remaining after full minutes','t%60','t%100',"exTime(125)==='2m 5s'"]
]
