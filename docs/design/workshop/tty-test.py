import tempfile,subprocess,os,pty,termios,fcntl,struct,time,select,re
from pathlib import Path
binary=Path(__file__).resolve().parent/'out/zrig.cjs'
test_state=tempfile.TemporaryDirectory()
def run(flags,commands,folder=None,cwd=None,editor="",width=76,height=24):
 folder=folder or tempfile.mkdtemp(dir=test_state.name)
 m,s=pty.openpty()
 fcntl.ioctl(s,termios.TIOCSWINSZ,struct.pack('hhhh',height,width,0,0))
 p=subprocess.Popen(['node',binary,*flags.split()],stdin=s,stdout=s,stderr=s,cwd=cwd,env={**os.environ,"EDITOR":editor,"ZRIG_WORKSHOP_CONFIG_HOME":"","XDG_STATE_HOME":folder})
 try:
  for keys,expect in commands:
   if keys is None:p.terminate()
   elif keys:os.write(m,keys)
   if not expect:continue
   buf=b'';end=time.monotonic()+(6 if expect=='Context compacted' else 2)
   while time.monotonic()<end and select.select([m],[],[],max(0,end-time.monotonic()))[0]:
    buf+=os.read(m,100000)
    if "--plain" in flags:assert buf.isascii() and b"\x1b" not in buf
    data=re.sub(r'\x1b\[[\d;]*m','',buf.decode(errors='replace'))
    if expect in data:break
   else:raise AssertionError((flags,keys,expect,buf[-450:]))
  assert p.wait(timeout=2)==0
  assert termios.tcgetattr(s)[3]&termios.ICANON
  print('Terminal passed',flags)
 finally:
  if p.poll() is None:p.terminate()
  os.close(m);os.close(s)
exit=(None,'\x1b[?1049l')
run('--first --ascii',[(b'','Do you trust'),(b'\r','Press Y'),(b'y','Choose a provider'),(b'\t\r','Try a prompt'),(b'@','Recent & modified'),(b'\t','Attached'),(b'\x1b','Remove'),(b'Fix CSV\r','Running'),(b'\x0e','Tab Review'),(b'\t','Approval request'),(b' ','writer.write'),(b'\x1b[D\r','Allowed once'),(b'\x0e','24 export tests passed'),(b'\x0b5','F5  Output'),(b'\x0b8','All commands'),(b'cargo\r','cargo test'),exit])
run('--continue --minimal',[(b'','Fix report exports'),(b'\x0b6','29% full'),(b'h','Compaction history'),(b'\r','Summary #3'),exit])
run('--ascii --no-motion',[(b'','Recent sessions'),(b'\x0b8','All commands'),(b'exit\r','\x1b[?1049l')])
run('--graphics --color truecolor --no-motion',[(b'','a=T,t=d,f=100'),(b'\x0b4','a=d,d=I'),exit])
run('--ascii',[(b'','Recent sessions'),(b'Fix CSV exports\r','Running'),(b'Next prompt\r','Next 1'),(b'\x06stop\r','Stop execution'),(b'\x1b[F\r','Held'),(b'\x12','Search inputs'),(b'\x1b','Ctrl+K H Run'),(b'\x0bh','Next prompt'),exit])

run('--continue --ascii',[(b'','Fix report exports'),(b'\x1b[H/re','/replay'),(b'\x1b[B','without running'),(b'\r','cargo test'),exit])
run('--minimal',[(b'','Recent sessions'),(b'/','Slash commands'),(b'usage','/usage'),(b'\r','F6  Usage'),exit])
run('--ascii',[(b'','Recent sessions'),(b'\x06','Slash commands'),(b'\x0b8','All commands'),exit])

run('--continue --ascii',[(b'','Fix report exports'),(b'\x06model ','Gemini Flash'),(b'sonnet\r','Apply model'),(b'\r','Claude Sonnet'),(b'\x06replay failed\r','Exit 101'),exit])
run('--minimal',[(b'','Recent sessions'),(b'/model zzz','No matching models'),(b'\x7f\x7f\x7f','Gemini Flash'),(b'\x7f','Slash commands'),exit])
run('--continue --ascii',[(b'','Fix report exports'),(b'\x06mo','Complete'),(b'\x1b[C','Gemini Flash'),(b'son\r','Apply model'),exit])
run('--minimal',[(b'','Recent sessions'),(b'/re','/replay'),(b'\x1b[C','Type a new session title'),exit])
run('--continue --ascii',[(b'','Fix report exports'),(b'\x06mo\x1b[C','Gemini Flash'),(b'son\x1b[C','/model Claude Sonnet'),(b'\r','Apply model'),exit])
run('--continue --minimal',[(b'','Fix report exports'),(b'\x06replay failed\x1b[C','/replay previous'),(b'\r','Exit 101'),exit])
run('--ascii --no-motion',[(b'','Recent sessions'),(b'/tmp','No matching commands'),(b'/report.csv','/tmp/report.csv'),(b' next','/tmp/report.csv next'),exit])
run('--minimal',[(b'','Recent sessions'),(b'/modle\r','No matching commands'),(b'\x7f\x7f\x7f\x7f\x7ftmp/file','/tmp/file'),exit])
run('--configured --ascii --no-motion',[(b'','Do you trust'),(b'y','Try a prompt'),(b'Check CSV\r','Running'),(b'/usage lim\r','Connected accounts'),(b'\x1b','Queue Enter'),(b'Test parser\r','Next 1'),(b'Draft\x1b[H\x1b[A','Input history'),(b'\x1b[A','/usage limits'),(b'\x1b[A','1 / 3'),(b'\x1b[B','/usage limits'),(b'\r','Connected accounts'),exit])
run('--configured --minimal',[(b'','Do you trust'),(b'y','Try a prompt'),(b'/rename Daily\r','Renamed'),(b'Pending\x1b[H\x1b[A','/rename Daily'),(b'\x1b[B','Pending'),(b'\x1b[A\x1b[C','Session title'),(b'!\r','Daily!'),exit])

run('--configured --ascii --no-motion',[(b'','Do you trust'),(b'y','Try a prompt'),(b'Check CSV\r','Running'),(b'Check JSON\r','Next 1'),(b'Skip this\r','Next 2'),(b'check\x1b[A','2 / 2'),(b'\x1b[A','Check CSV'),(b'\x1b[B','Check JSON'),(b'\x1b[B','check'),exit])
run('--configured --minimal',[(b'','Do you trust'),(b'y','Try a prompt'),(b'Check CSV\r','Running'),(b'xyz\x1b[A','No matching inputs'),(b'\x1b[H\x1b[A','Input history'),(b'\x1b[B','xyz'),exit])
run('--configured --ascii --no-motion',[(b'','Do you trust'),(b'y','Try a prompt')]+[(b'/usage\r','F6  Usage'),(b'\x1b','Try a prompt')]*5+[(b'\x1b[A','1 / 1'),(b'\x1b[BCheck CSV\r','Running'),(b'/usage\r','F6  Usage'),(b'\x1b','Queue Enter'),(b'\x1b[A','3 / 3'),(b'\x1b[A','Check CSV'),(b'\x1b[A','1 / 3'),exit])
run('--configured --minimal',[(b'','Do you trust'),(b'y','Try a prompt'),(b'Check A\r','Running'),(b'Check A\r','Next 1'),(b'Check A\r','Next 2'),(b'\x1b[A','1 / 1'),exit])
run('--ascii --no-motion',[(b'','Recent sessions'),(b'Check release archive\r','Running'),(b'/new\r','Recent sessions'),(b'Check release\x1b[A','Check release archive'),(b'\x1b[B','Check release'),(b'\x0b2glyphs\r','~/dev/zterm'),(b'Check release\x1b[A','No matching inputs'),exit])
run('--minimal',[(b'','Recent sessions'),(b'\x0b2glyphs\r','~/dev/zterm'),(b'/new\r','~/dev/zterm'),(b'Test the new\x1b[A','Test the new glyphs.'),(b'\x1b[B','Test the new'),(b'\x0b2installer\r','~/dev/zrig'),(b'Test the new\x1b[A','No matching inputs'),exit])
run('--ascii --no-motion',[(b'','rig-lead'),(b'Verify release artifacts\r','Running'),(b'\x0bA','rig-review'),(b'Verify release\x1b[A','No matching inputs'),(b'\x0ba','rig-lead'),(b'/new\r','Recent sessions'),(b'Verify release\x1b[A','Verify release artifacts'),exit])
run('--minimal',[(b'','rig-lead'),(b'\x0ba','rig-review'),(b'/rename Review only\r','Renamed'),(b'\x0ba','rig-lead'),(b'/ren\t\x1b[A','No matching inputs'),(b'\x0ba','rig-review'),(b'\x1b[A','/rename Review only'),exit])

# Four real processes share one temporary, isolated state directory.
folder=tempfile.mkdtemp(dir=test_state.name)
up=b'\x1b[A'
ready=(b'','Recent sessions')
run('--minimal',[ready,(b'Verify durable input\r','Running'),exit],folder)
run('--ascii --no-motion',[ready,(b'Verify du'+up,'Verify durable input'),(b'\x0ba','rig-review'),
 (b'Verify du'+up,'No matching inputs'),(b'\x0ba','rig-lead'),
 (b'\x06recall off\r','Memory only'),(b'Private example\r','Running'),(up,'Private example'),exit],folder)
files=list(Path(folder).rglob('zrig-workshop-*.json'))
assert len(files)==1 and files[0].stat().st_mode&0o777==0o600
assert 'Private example' not in files[0].read_text()
run('--minimal',[ready,(b'Private'+up,'No matching inputs'),(b'\x06recall on\r','Saving locally'),exit],folder)
run('--ascii',[(b'','Private'),(b'\x15Verify du'+up,'Verify durable input'),exit],folder)
run('--minimal',[ready,(b'\x12durable','Verify durable input'),(b'\r','Prompt · zrig'),exit],folder)
run('--configured --ascii',[(b'','Do you trust'),(b'y','Try a prompt'),(b'\x12','No inputs yet'),
 (b'\x1b','Try a prompt'),(b'Check the archive\r','Running'),(b'Check the release archive\r','Next 1'),
 (b'Draft\x12ARCHIVE','2 matches'),(b'\x12','Check the archive'),(b'\r','Queue Enter'),(b'\x1b','Draft'),exit])
run('--minimal',[ready,(b'/usage limits\r','Connected accounts'),(b'\x1b','Recent sessions'),
 (b'/search\r','Search inputs'),(b'limi','1 match'),(b'\r','Command · zrig'),(b'\r','Connected accounts'),exit])
run('--ascii',[ready,(b'\x0b8search input\r','Search inputs'),(b'xyzabc\r','No matching inputs'),
 (b'\x1b','Recent sessions'),(b'\x0ba','rig-review'),(b'\x12quoting','Review the CSV quoting tests.'),exit])
run('--ascii',[ready,(b'Fix the CSV export tests on Linux\r','Running'),
 (b'Check CSV on macOS\r','Next 1'),(b'\x12csv','2 matches'),(b' linux','1 match'),
 (b'\r','Fix the CSV export tests on Linux'),(b'\x1b','Queue Enter'),
 (b'\x12LiNuX   csV','1 match'),(b' windows','No matching inputs'),exit])
run('--minimal',[ready,(b'/rename Linux CSV export\r','Renamed'),(b'\x12csv /ren','1 match'),
 (b'\r','Command · zrig'),(b'\x1b','Send Enter'),exit])

# Deletion is immediate, scoped and persists. Only Y confirms a bulk clear.
folder=tempfile.mkdtemp(dir=test_state.name)
delete=b'\x1b[3~'
undo=b'\x1a'
run('--ascii',[ready,(b'Check export records\r','Running'),(b'\x12records','1 match'),
 (delete,'Removed from input history'),(undo,'Input restored'),(delete,'No matching inputs'),exit],folder)
run('--minimal',[ready,(b'\x12records','No matching inputs'),(b'\x1b','Recent sessions'),
 (b'/rename Keep this title\r','Renamed'),(b'/clearhistory\r','Clear input history?'),
 (b'\x1b','Recent sessions'),(b'\x12title','/rename Keep this title'),(b'\x1b','Recent sessions'),
 (b'\x0b8clear input\r','Clear input history?'),(b'y','Input history cleared'),exit],folder)
run('--ascii',[ready,(b'\x12','No inputs yet'),(b'\x0ba','rig-review'),
 (b'\x12','Review the CSV quoting tests.'),exit],folder)
run('--minimal',[ready,(b'\x12glyph','No matching inputs'),(b'\x1b','Recent sessions'),
 (b'\x0b2glyphs\r','~/dev/zterm'),(b'\x12glyph','Test the new glyphs.'),exit],folder)

# Composer keyboard, literal bracketed paste, editor and restart.
paste=lambda text:b'\x1b[200~'+text+b'\x1b[201~'
long_log=b'\n'.join(('row %d / log entry'%i).encode() for i in range(300))
folder=tempfile.mkdtemp(dir=test_state.name)
run('--minimal',[ready,(b'Check logs\x0a','2 / 2'),(paste(long_log),'[Pasted 300 lines]'),
 (b'\x0bp','Edit paste'),(b'\x1b[1;5F','row 299'),(b'\x1b','[Pasted 300 lines]'),exit],folder)
run('--ascii --no-motion',[(b'','[Pasted 300 lines]'),(b'\x18','Draft editor'),
 (b'\x18','[Pasted 300 lines]'),(b'\r','more lines'),(b'\x0bt','Submitted prompt'),
 (b'\x1b[F','row 299'),(b'\x1b','more lines'),exit],folder)
run('--minimal',[ready,(paste(b'/exit\n@notes\n'),'@notes'),(b'\x1a','Ask zrig'),(b'\x1bz','@notes'),
 (b'\x1b[13;2u','4 / 4'),(b'one two','one two'),(b'\x17','one '),(b'\x19','one two'),exit])
run('--ascii',[ready,(b'Test one\r','Running'),(b'Second\x0aprompt\r','Next 1'),
 (b'Go\x0aleft\x1b[13;5u','Steered'),exit])
run('--minimal',[ready,(paste(b'x'*501),'[Pasted 501 chars]'),(b'\x7f','Ask zrig'),
 (b'\x18','Draft editor'),(b'abc\rdef','def'),(b'\x18','2 / 2'),exit])

# Keyboard-only file picker, including a real restart with changed content.
run('--minimal',[ready,(b'owner@example.org','owner@example.org'),(b' @rptcsv','@rptcsv'),(b'\r','@src/report/csv.rs'),exit])
run('--ascii --no-motion',[ready,(b'@#write_record','@#write_record'),(b' ','Lines 10-20'),(b'\t','Attached 1'),
 (b'\x1b','csv.rs:10-20'),(b'\x0bf','Draft attachments'),(b'\x7f','Ask zrig'),exit])
run('--minimal',[ready,(b'@customers\t','Large attachment'),(b'\x1b[B\r','Preview'),
 (b'\x1b[B\t','Attached 1'),(b'\x1b','customers.csv:1-2'),exit])
folder=tempfile.mkdtemp(dir=test_state.name)
run('--ascii --no-motion',[ready,(b'@src/main.rs:42-87\t','Attached 1'),(b'\x1b','main.rs:42-87'),
 (b'\x0bc','Changed'),exit],folder)
run('--minimal',[(b'','main.rs:42-87'),(b'\r','File changed'),(b'r','Running'),exit],folder)
run('--minimal',[ready,(b'\x0bi@#write','Symbols need zexplore'),(b'\x0bi','write_record'),exit])
run('--minimal',[ready,(b'@','Recent & modified'),(paste(b'src/main.rs:45-55'),'@src/main.rs:45-55'),(b'\r','@src/main.rs:45-55'),exit])

# Permission modes, the sandbox, approval grants and exported decision records.
import json
folder=tempfile.mkdtemp(dir=test_state.name)
run('--minimal',[ready,(b'\x0f','Permissions'),(b' ','Current access'),(b'p','Policy sources'),
 (b'\x1b','Current access'),(b'\x1b','Edit mode'),(b'\x1b[A\r','Expand permissions'),(b'y','Auto'),exit],folder)
run('--continue --ascii --no-motion',[(b'','Auto'),(b'\x0bn','Blocked crates.io'),(b'\x0bn','x2'),
 (b'\x0bx','Decision #'),(b'\x1b','Offline retry'),(b'\x0b8export audit\r','Export audit log'),
 (b'\r','zrig-decisions-'),exit],folder)
[export]=list((Path(folder)/'zrig-workshop').glob('zrig-decisions-*.json'))
journal=json.loads(export.read_text())
assert journal['simulated'] and len([a for a in journal['decisions'] if a['action']=='Connect'])==2
assert export.stat().st_mode & 0o777==0o600
run('--minimal',[ready,(b'\x0bb','Missing dependency'),(b'\t','Supply cache'),(b'c','Offline retry'),
 (b'\x0bz','Reduced'),(b'\x0bz','Execution paused'),(b'\x0bz','zcage restored'),(b'\x0e','24 export tests passed'),exit])
run('--ascii --no-motion',[ready,(b'Fix CSV\r','Running'),(b'\x0e','Tab Review'),
 (b'\t ','Allow for session'),(b'\x1b[D\x1b[D\r','Allowed for this session'),
 (b'\x0fg','Session grants'),(b'r','Revoke edit access'),(b'y','Grant revoked'),exit])
run('--minimal',[ready,(b'/permissions plan\r','Edit mode'),(b'\r','Plan'),(b'Fix CSV\r','Running'),
 (b'\x0e','No edits'),(b'/decisions\r','Decisions'),(b'\r','Decision #'),exit])
# Settings workshop
import tomllib
folder=tempfile.mkdtemp(dir=test_state.name)
base=Path(folder)/'zrig-workshop'
personal=base/'config.toml'
down=b'\x1b[B'
run('--minimal',[ready,(b'/settings compact\r','Autocompact'),(b'\r','Enter Choose scope'),
 (down+b'\r','Where should this apply'),(down+b'\r','Saved'),(b' ','Why Ask first'),exit],folder)
assert tomllib.loads(personal.read_text())['agent']['zrig']['rig-lead']['context']['autocompact']=='ask'
run('--minimal',[ready,(b'/settings compact\r','Ask first'),(b' ','Why Ask first'),(b'\x1b[3~','After reset'),(b'\r','Removed'),exit],folder)
assert 'autocompact' not in personal.read_text()
run('--minimal',[ready,(b'/config edit\r','Personal TOML'),(b'\r[context]\rautocompact = "manual"\x18','Review reload'),
 (b'\r','Reloaded'),(b'\x1b','Recent sessions'),(b'/config export\r','Export the current'),(b'\r','zrig-preferences-'),exit],folder)
data=tomllib.loads(next(base.glob('zrig-preferences-*.toml')).read_text())
assert data['context']['autocompact']=='manual' and 'permissions' not in data
run('--minimal --set context.autocompact=ask',[ready,(b'/settings compact\r','Command line'),(b'\r','Process override'),exit],folder)
assert tomllib.loads(personal.read_text())['context']['autocompact']=='manual'
personal.write_text('[context]\nautocompact = "nonsense"\n')
run('--minimal',[(b'','Invalid context'),(b'/settings compact\r','Manual'),(b'\x1b','Recent sessions'),(b'/config check\r','Invalid context'),exit],folder)
personal.write_text('# preserved\n')
repo=Path(folder)/'checkout'
(repo/'.zrig').mkdir(parents=True)
(repo/'.zrig/config.toml').write_text('[context]\nwarning = 73\n[models]\nmodel = "gemini-flash"\n')
run('--minimal',[(b'','Do you trust'),(b'y','Try a prompt'),(b'/settings context.warning\r','73%'),(b' ','Project file'),exit],folder,repo)
editor=Path(folder)/'editor.py'
editor.write_text("import sys\nfrom pathlib import Path\nPath(sys.argv[1]).write_text('[context]\\nwarning = 82\\n')\n")
run('--minimal',[ready,(b'/config edit\r','Review reload'),(b'\r','Reloaded'),(b'\x1b','Recent sessions'),(b'/settings context.warning\r','82%'),exit],folder,editor='python3 '+str(editor))
(base/'policy.toml').write_text('[permissions]\nmode = "auto"\n')
run('--minimal',[(b'','Execution paused'),(b'Test this\r','Invalid organization'),exit],folder)
# Offline plugins and MCP
run('--minimal',[ready,(b'/plugins\r','Plugins & MCP'),(b'git\r','3 of 18'),(b'\r','GitHub  /  Tools'),
 (b'create_issueR','Approval request'),(b' ','"title"'),(b'\x1b[D\r','Simulated external write'),(b'd','Decision #'),exit])
run('--ascii --no-motion',[ready,(b'/mcp issue\r','Create an issue'),(b'\x1b','Tab Review'),(b'\t','Approval request'),
 (b'\x1b[C\r','Recent sessions'),(b'/decisions\r','Denied'),exit])
run('--minimal',[ready,(b'/mcp docs\r','Only a summary'),(b'\r','Section 90'),(b'\x0b6','X MCP'),(b'x','Loaded definitions'),exit])
run('--minimal',[ready,(b'/mcp interrupt\r','Approval request'),(b'\x1b[D\r','Outcome unknown'),(b'\x0b5','Unknown'),exit])
run('--ascii --no-motion',[ready,(b'\x0bm','MCP servers'),(b'linear\r\r','Simulated browser sign-in'),(b'y','Signed in'),exit])
run('--minimal',[ready,(b'/mcp import\r','Sample mcp.json'),(b'\ry','Imported 1'),exit])
run('--minimal',[ready,(b'/mcp project\r','Review source'),(b'y','Source reviewed'),exit])
run('--minimal',[ready,(b'@mcp/docs','csv.md'),(b'\t','Attached'),exit])
run('--minimal',[ready,(b'/plugins update\r','Review update'),(b'y','Updated to 1.1'),exit])
run('--minimal',[ready,(b'/mcp drop\r','Retrying'),(b'','Transient failure'),(b'','1s left'),(b'','Ready'),exit])
# Knowledge
folder=tempfile.mkdtemp(dir=test_state.name)
run('--minimal',[ready,(b'/remember Run reports on spark\r','Remember this?'),(b'\r','Saved'),exit],folder)
assert 'Run reports on spark' in (Path(folder)/'zrig-workshop/zrig-knowledge-agent-rig-lead-zrig.md').read_text()
run('--minimal',[ready,(b'/memory spark\r','Run reports on spark'),(b' ','Origin'),exit],folder)
run('--minimal',[ready,(b'/forget spark\r','Forget this memory?'),(b'y','Forgotten'),exit],folder)
run('--minimal',[ready,(b'/instructions\r','Project rules'),(b'!','Combined instructions'),exit])
run('--minimal',[ready,(b'\x0b6g','Guidance total'),exit])
run('--minimal',[ready,(b'/skill create\r','Edit Skills'),(b'\x18','Review changes'),(b'y','Saved'),exit])
# Context workshop
folder=tempfile.mkdtemp(dir=test_state.name)
run('--minimal',[ready,(b'/task Review CSV tests\r','Running'),(b'/tasks\r','F3  Tasks'),(b'\r','Task details'),exit],folder)
run('--continue --minimal',[(b'','Review CSV tests'),(b'\x0b6\r','Reclaim'),(b'x','Request preview'),exit],folder)
run('--continue --minimal',[(b'','Fix report exports'),(b'\x15/compact Keep quotes\r','Keep quotes'),(b'f','Summary failed'),(b'\r','Compacting'),(b'','Context compacted'),exit])
run('--minimal',[ready,(b'/isolation\r','Continuous'),(b'\x1b[B\r','Automatic'),exit])
# Routing
run('--minimal',[ready,(b'\x0b7','F7  Model'),(b'!','F7  Routing'),(b'p','Intelligence profile'),(b'\x1b[B\r','Review assignments'),(b'\r','Profile applied'),(b't','Routing test'),exit])
run('--minimal',[ready,(b'/local install\r','Model catalogue'),(b'\r','Coder 7B'),(b'i','Installing'),(b' ','Paused'),(b'x','Ready for installation'),exit])
run('--minimal',[ready,(b'/advise How to verify CSV?\r','Consulting'),(b'','round trips'),(b'd','Routing decision'),exit])
run('--minimal',[ready,(b'/routingbudget\r','Task budget'),(b'\x1b[C','$1'),exit])
run('--minimal',[ready,(b'/providers\r','F7  Providers'),(b'p','Private repository'),exit])
# Onboarding
run('--first --minimal',[(b'','Do you trust'),(b'r','Restricted'),(b'\r','Try a prompt'),(b'Hello\r','Restricted mode'),(b'/trust\r','Repository trust'),exit])
run('--first --minimal',[(b'','Do you trust'),(b'y','Choose a provider'),(b'/doctor\r','zrig doctor'),(b'x','Redacted diagnostic preview'),exit])
run('--first --minimal',[(b'','Do you trust'),(b'y','Choose a provider'),(b'openai\r','Review API billing'),(b'\r','Confirm metered access'),(b'y','Connected'),exit])
run('--offline --minimal',[(b'','Local models'),(b'\r','Effective window'),(b'\r','Qwen 8B'),exit])
run('--minimal',[ready,(b'/login google\r','Browser sign-in'),(b'\r','Simulate sign-in'),(b'\r','Complete sign-in'),(b'x','Authorisation expired'),exit])
folder=tempfile.mkdtemp(dir=test_state.name)
run('--minimal',[ready,(b'\x0b9','F9  Evidence'),(b'\x0bv','Workshop scenarios'),(b'\r','Checks passed'),(b'e','Export'),(b'\r','Preview'),(b'e','Exported status'),exit],folder)
import json
record=json.loads(next(Path(folder).rglob('zrig-evidence-*.json')).read_text())
assert record['simulation'] and record['check']=='Checks passed'
run('--ascii',[ready,(b'/checkpoint baseline\r','Checkpoint created'),(b'\x1b','Recent sessions'),(b'/checkpoints\r','baseline'),exit])
run('--minimal',[ready,(b'\x0b0','F10  Execution'),(b'j','Scenarios'),(b'\r','Healthy execution'),(b' ','$0.48'),(b'v','Acceptance'),(b' ','Checks passed'),(b' ','Independently reviewed'),(b' ','Acceptance verified'),exit])
run('--ascii --profile autonomous --budget 5usd --deadline 2h',[ready,(b'/execution\r','Autonomous'),(b'b','$5.00'),exit])
run('--minimal',[ready,(b'\x0bj','Scenarios'),(b'\x1b[B\r','Supervised execution'),(b'i','Approve once'),exit])
folder=tempfile.mkdtemp(dir=test_state.name)
run('--minimal',[ready,(b'Run tests\r','Running'),(b'\x0b0l','Lifecycle'),exit],folder)
run('--minimal --recover',[(b'','Recover from snapshot'),(b'\x1b[F\r','Restored · no model call'),(b'p','Running'),(b'\x1b','Overview'),(b'\x0b9','F9  Evidence'),exit],folder)
run('--minimal',[ready,(b'Run tests\r','Running'),(b'/exit\r','Save and exit'),(b'\x1b[B\r','\x1b[?1049l')],folder)
for i,code in [(1,0),(4,3),(17,5),(25,4)]:
 proc=subprocess.run(['node',binary,'run','--scenario',str(i),'--json'],capture_output=True)
 assert proc.returncode==code and json.loads(proc.stdout)['simulation']
# Presentation overrides and pre-trust access
run('--first --theme light --high-contrast --color truecolor',[(b'','Do you trust'),(b'\x0bq','Appearance & accessibility'),(b'\x1b','Do you trust'),exit])
run('--theme light --color 256',[(b'','Recent sessions'),(b'\x0bq','Appearance & accessibility'),exit])
run('--theme light --color 16',[(b'','Recent sessions'),(b'\x0bq','Appearance & accessibility'),exit])
run('--plain',[(b'','Recent sessions'),(b'\x0bq','Appearance & accessibility'),(b'\x1b','Recent sessions'),(None,'')],width=44,height=15)
run('--linear --theme light',[(b'','Recent sessions'),(b'\x0bw','Review'),(b'\t','No selection'),(b'2','Selected 2'),(b'\r','Denied'),(None,'')])
run('--no-color --ascii',[(b'','Recent sessions'),(b'\x0bq','Appearance & accessibility'),(None,'')],width=62,height=20)
run('--minimal',[ready,(b'Run tests\r','Running'),(b'Temporary','Temporary'),(b'\x03','Input cleared'),(b'\x03','Save and exit'),(b'\x1b','Running'),(b'\x1b','CSV'),(b'\x03','Save and exit'),(b'\x1b[B\r','\x1b[?1049l')])
run('--minimal',[ready,(b'\x03','\x1b[?1049l')])
test_state.cleanup()
