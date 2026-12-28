// Offline guidance, MCP discovery and transactional tooling/SDK upgrade checks.
import assert from 'node:assert/strict';
import {CLI_EXIT,cliData,assertCliFailure} from './lib/cli-result.mjs';
import {execFileSync,spawn,spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {mkdirSync,readFileSync,writeFileSync,copyFileSync,chmodSync,statSync,rmSync,existsSync} from 'node:fs';
import {resolve,join} from 'node:path';
const root=resolve(import.meta.dirname,'..'),out=join(process.env.MIY_EVIDENCE_DIR||join(root,'.local/evidence'),'cli-guidance',Date.now().toString(36));mkdirSync(out,{recursive:true});
const suffix=process.platform==='win32'?'.exe':'',binary=join(out,'miy'+suffix);copyFileSync(process.env.MIY_CLI_BINARY||join(root,'target/debug/miy'+suffix),binary);
const env={...process.env,MIY_CONFIG_DIR:join(out,'config'),MIY_CREDENTIAL_BACKEND:'file',CI:'true'};delete env.MIY_CONTEXT;
const checks=[],hash=p=>createHash('sha256').update(readFileSync(p)).digest('hex');
const run=(file,args,cwd=root)=>execFileSync(file,args,{cwd,env,encoding:'utf8',stdio:['ignore','pipe','pipe'],maxBuffer:16*1024*1024});
const cli=(args,cwd=root)=>cliData(run(binary,['--output','json',...args],cwd));
const app=(args,cwd)=>cli(['app',...args],cwd);
const ok=message=>{checks.push(message);console.log('PASS '+message);};
function fails(args,cwd,exit,pattern){let failure;try{run(binary,['--output','json',...args],cwd);}catch(error){failure=error;}return assertCliFailure(failure,exit,pattern);}
function cargoPackages(text){
 // Cargo's generated lock format uses standalone package tables and quoted
 // scalar identity fields. Dependencies may grow; existing package identities
 // and checksums must remain unchanged during the explicit SDK migration.
 return text.split(/^\[\[package\]\]\s*$/m).slice(1).map(block=>{
  const row={};for(const match of block.matchAll(/^(name|version|source|checksum)\s*=\s*("(?:[^"\\]|\\.)*")\s*$/gm))row[match[1]]=JSON.parse(match[2]);
  assert(row.name&&row.version,'invalid Cargo package identity');return row;
 });
}
const cargoKey=row=>JSON.stringify([row.name,row.version,row.source||'',row.checksum||'']);
async function mcp(cwd){
 const child=spawn(join(cwd,'.miy-tools/miy'+suffix),['mcp'],{cwd,env,stdio:['pipe','pipe','pipe']});let buffer='',sequence=0;const pending=new Map();
 child.stdout.on('data',bytes=>{buffer+=bytes;let n;while((n=buffer.indexOf('\n'))>=0){const line=buffer.slice(0,n);buffer=buffer.slice(n+1);if(line.trim()){const value=JSON.parse(line);pending.get(value.id)?.(value);}}});
 function call(method,params){const id=++sequence;return new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(Error('MCP timeout')),10000);pending.set(id,value=>{clearTimeout(timer);pending.delete(id);resolve(value);});child.stdin.write(JSON.stringify({jsonrpc:'2.0',id,method,params})+'\n');});}
 try{
  const init=(await call('initialize',{protocolVersion:'2025-03-26',capabilities:{},clientInfo:{name:'guidance-regression',version:'1'}})).result;
  for(const feature of ['tools','resources','prompts'])assert(init.capabilities[feature]);
  child.stdin.write(JSON.stringify({jsonrpc:'2.0',method:'notifications/initialized'})+'\n');
  const component=(await call('tools/list',{})).result.tools.find(t=>t.name==='get_component');
  assert.deepEqual(component.inputSchema.required,['name']);
  for(const field of ['name','version','file','offset'])assert(component.inputSchema.properties[field]);
  const mismatch = await call('tools/call',{name:'get_development_context',arguments:{expectedProjectFingerprint:'0'.repeat(64)}});
  assert.equal(mismatch.result.isError,true);
  assert.equal(JSON.parse(mismatch.result.content[0].text).error.code,'mcp_project_mismatch');
  const docs=(await call('resources/list')).result.resources;
  assert.deepEqual(docs.map(d=>d.uri),['miy://contracts/v1alpha1','miy://guides/sdk','miy://guides/api','miy://guides/workflow']);
  const bundled=new Map();
  for(const {uri,mimeType} of docs){
   const entry=(await call('resources/read',{uri})).result.contents[0];
   assert.equal(entry.uri,uri);assert.equal(entry.mimeType,mimeType);
   bundled.set(uri,entry.text);
  }
  const contract=JSON.parse(bundled.get('miy://contracts/v1alpha1'));
  const workflow = bundled.get('miy://guides/workflow');
  for (const client of ['.agents', '.claude']) {
    const installed = readFileSync(join(cwd, client, 'skills/miy-cli/references/workflow.md'), 'utf8');
    assert.equal(installed, workflow, client + ' installed workflow differs from the running project MCP');
  }
  assert(manual.includes(workflow.replace('[command reference](commands.md)', 'command reference below')));
  assert.equal(contract.guidance,bundled.get('miy://guides/sdk'));
  assert(contract.guidance.startsWith('# MIY application bundle '+contract.bundleVersion+'\n'));
  assert(!contract.guidance.includes('miy registration approve'));
  assert(contract.guidance.includes('app register --dev-visibility private'));
  const defaultUi=JSON.parse(readFileSync(join(root,'templates/rust-react/miy.components.json'))).defaults.ui;
  assert(contract.guidance.includes('component update ui --version '+defaultUi));
  assert.equal(bundled.get('miy://guides/api'),cli(['describe','--topic','api'],cwd).guide);
  assert.equal((await call('resources/read',{uri:'miy://guides/unknown'})).error.code,-32002);
  const prompts=(await call('prompts/list')).result.prompts;
  assert.deepEqual(prompts.map(p=>p.name),['develop_app','review_dev_release','verify_isolation']);
  for(const {name} of prompts){
   const messages=(await call('prompts/get',{name,arguments:{}})).result.messages;
   assert.equal(messages.length,1);assert.equal(messages[0].role,'user');
   assert.match(messages[0].content.text,/get_development_context/);
  }
  for(const params of [{name:'unknown'},{name:'develop_app',arguments:{unexpected:'value'}}])
   assert.equal((await call('prompts/get',params)).error.code,-32602);
  for(const [arguments_,args] of [[{},['describe']],[{command:'app deploy'},['describe','--command','app deploy']],[{search:'job'},['describe','--search','job']],[{topic:'updates'},['describe','--topic','updates']],[{topic:'harness'},['describe','--topic','harness']],[{topic:'api'},['describe','--topic','api']]]){
   const reply=await call('tools/call',{name:'get_cli_help',arguments:arguments_});assert(!reply.result.isError);assert.deepEqual(JSON.parse(reply.result.content[0].text),cli(args,cwd));
  }
 }finally{child.stdin.end();await new Promise(resolve=>child.on('exit',resolve));}
}
const fresh=join(out,'한글 app');
const initialized = app(['init', fresh, '--id', 'cli-guidance-probe', '--name', 'CLI guidance probe']);
assert.equal(initialized.appKey, 'cli-guidance-probe');
assert.equal(initialized.appInstanceId, null);
const wrongTarget=join(out,'mismatched-app');
fails(['--app','other-app','app','init',wrongTarget,'--id','cli-guidance-probe','--name','Conflicting selector'],root,CLI_EXIT.conflict,/app_instance_mismatch/);
assert(!existsSync(wrongTarget));
assert.match(initialized.next[0], /context init/);
assert(initialized.next.includes('miy auth status'));
assert(!initialized.next.includes('miy auth login'));
assert(initialized.next.some(step => step.includes('login_required') && step.includes('reauthentication_required')));
assert(initialized.next.some(step => step.includes('get_development_context') && step.includes('app dev-context')));
const summary=cli(['describe'],fresh),all=cli(['describe','--all'],fresh),lock=JSON.parse(readFileSync(join(fresh,'miy.cli.json'))),bundle=JSON.parse(readFileSync(join(fresh,'miy.bundle.json')));
assert.equal(lock.cliVersion,summary.cliVersion);assert.equal(lock.bundleVersion,bundle.bundleVersion);
const currentGuidance = app(['check', '--harness-only'], fresh).guidance;
for (const file of ['docs/CONTRACT.md', '.agents/skills/miy-cli/references/workflow.md', '.claude/skills/miy-cli/references/workflow.md']) {
  const text = readFileSync(join(fresh, file), 'utf8');
  for (const permission of readFileSync(join(root, 'crates/miy/src/frame-features.txt'), 'utf8').trim().split('\n'))
    assert(text.includes('`frame:' + permission + '`'), file + ' missing browser feature ' + permission);
}
const apiGuide = cli(['describe', '--topic', 'harness'], fresh);
const apiTopic = cli(['describe', '--topic', 'api'], fresh);
assert(summary.topics.some(({topic}) => topic === 'api'));
assert.equal(apiTopic.path, apiGuide.apiGuide);
for (const guide of [apiGuide.guide, readFileSync(join(fresh,'.agents/skills/miy-cli/references/workflow.md'),'utf8')]) {
  assert(guide.includes('`platform-components/miy.components.lock.json`'));
}
assert.equal(apiTopic.guide, apiGuide.apiGuidance);
assert.equal(apiTopic.authenticationRequired, false);
assert.match(initialized.templateVersion, /^sha256:[0-9a-f]{64}$/);
assert.equal(initialized.templateVersion, lock.templateVersion);
assert.equal(initialized.guidanceVersion, lock.guidanceVersion);
assert.equal(currentGuidance.availableTemplateVersion, lock.templateVersion);
assert.equal(currentGuidance.templateVersion, lock.templateVersion);
assert.equal(currentGuidance.availableGuidanceVersion, lock.guidanceVersion);
assert.equal(currentGuidance.guidanceVersion, lock.guidanceVersion);
assert.equal(currentGuidance.setupRequired, false);
assert.equal(currentGuidance.upgradeRequired,false);
assert.equal(currentGuidance.nextCommand,null);
assert.equal(currentGuidance.mcpConfigurationValid,true);
for (const [name, sql] of [
  ['0001_duplicate.sql', 'SELECT 1;'],
  ['0002_transaction.sql', 'BEGIN; SELECT 1; COMMIT;'],
  ['0002_commit.sql', 'SELECT 1; /* release */ COMMIT; SELECT 2;'],
]) {
  const file = join(fresh, 'migrations', name);
  writeFileSync(file, sql, { flag: 'wx' });
  try {
    const error = fails(['app','check','--harness-only'], fresh, CLI_EXIT.environment);
    assert.equal(error.code, 'migration_contract_invalid');
  } finally { rmSync(file); }
}
ok('the quick check rejects duplicate migration versions and transaction control before a build');
const ordinaryMigration = join(fresh,'migrations/0002_inventory.sql');
try {
  assert.equal(existsSync(join(fresh,'src/business.json')), false);
  writeFileSync(ordinaryMigration,'CREATE TABLE app.inventory(id bigint PRIMARY KEY, title text NOT NULL);\n');
  app(['check','--harness-only'], fresh);
  ok('an ordinary private table needs no resource model or integration configuration');
} finally { rmSync(ordinaryMigration,{force:true}); }
rmSync(join(fresh,'.pi/mcp.json'));
const missingSetup=app(['check','--harness-only'],fresh).guidance;
assert.equal(missingSetup.cliGuidanceCurrent,true);
assert.equal(missingSetup.mcpConfigurationValid,false);
assert.equal(missingSetup.setupRequired,true);
assert.equal(missingSetup.nextCommand,'miy app setup');
app(['setup'],fresh);
const defaultsPath=join(fresh,'miy.components.json'),defaultsBytes=readFileSync(defaultsPath);
try{
 writeFileSync(defaultsPath,JSON.stringify({protocol:'miy.component/v1',defaults:{ui:'99.0.0'}}));
 for(const args of [['app','setup'],['app','check','--harness-only'],['component','check']]){
  fails(args,fresh,CLI_EXIT.environment,/protected_bundle_modified: miy\.components\.json.*miy component update ui/);
 }
}finally{writeFileSync(defaultsPath,defaultsBytes);}
ok('quick checks separate missing local tools from modified protected component defaults');
assert.equal(apiGuide.apiGuidance, readFileSync(join(fresh, apiGuide.apiGuide), 'utf8'));
assert.equal(apiGuide.guidanceVersion, lock.guidanceVersion);
assert.match(apiGuide.guide, /delegation_unavailable/);
assert.match(apiGuide.apiGuidance, /\.routes\(routes!\(get_note\)\)/);
const manifestPath = join(fresh, 'manifest.json');
const originalManifest = readFileSync(manifestPath, 'utf8');
try {
  const manifest = JSON.parse(originalManifest);
  const frames = readFileSync(join(root, 'crates/miy/src/frame-features.txt'), 'utf8').trim().split('\n').map(name => 'frame:' + name);
  manifest.requestedPermissions = ['database', ...frames];
  writeFileSync(manifestPath, JSON.stringify(manifest));
  app(['check', '--harness-only'], fresh);
  manifest.requestedPermissions = ['database', 'frame:*'];
  writeFileSync(manifestPath, JSON.stringify(manifest));
  fails(['app','check','--harness-only'], fresh, CLI_EXIT.environment, /unsupported_permission/);
  ok('CLI accepts individual browser features and rejects blanket delegation');
} finally {
  writeFileSync(manifestPath, originalManifest);
}
const apiSource = join(fresh, 'src/api.rs');
const cleanSource = readFileSync(apiSource, 'utf8');
try {
  const secondRead = '#[utoipa::path(get, path = "/note")] async fn read_note() {}';
  writeFileSync(apiSource, cleanSource.replace('routes!(ping)', 'routes!(ping, read_note)') + '\n' + secondRead);
  const findings = () => app(['check', '--harness-only'], fresh).findings;
  assert(findings().some(item => item.code === 'api_routes_method_overlap' && item.path === 'src/api.rs' && item.line > 0));
  const writes = secondRead.replace('{}', '{ sqlx::query("INSERT INTO personal VALUES ($1)").bind(body).execute(&pool).await?; }');
  writeFileSync(apiSource, cleanSource + '\n' + writes);
  const violation = findings().find(item => item.code === 'api_read_handler_sql_write');
  assert(violation?.line > 0 && !JSON.stringify(violation).includes('personal'));
  writeFileSync(apiSource, cleanSource + '\n' + writes.replace('path(get', 'path(put'));
  assert(!findings().some(item => item.code === 'api_read_handler_sql_write'));
  writeFileSync(apiSource, cleanSource + `
async fn storage_probe(identity: Identity) {
    let request_id = format!("qa-private-{user_id}");
    let file = identity.files_create(&FileCreate {
        request_id: request_id.clone(), mime: "text/plain; charset=utf-8".into(),
    }).await?;
    let _ = identity.files_attach(&file.id, "private-note", &request_id).await;
    identity.files_download(&file.id).await?;
}`);
  const storage = findings().filter(f => f.code.startsWith('storage_'));
  assert.deepEqual(storage.map(f => f.code).sort(), [
    'storage_attach_result_ignored', 'storage_mime_invalid', 'storage_read_permission_missing',
    'storage_request_id_invalid', 'storage_write_permission_missing',
  ]);
  assert(storage.every(item => item.path === 'src/api.rs' && item.line > 0));
  assert.doesNotMatch(JSON.stringify(storage), /qa-private|private-note|charset=utf-8/);
} finally {
  writeFileSync(apiSource, cleanSource);
}
ok('API and Storage checks flag overlapping routes, writes, permissions and reservation issues without exposing input');
assert(!summary.commands.some(row=>row.command.includes(' ')),'default discovery must remain compact');
for(const [path,expected]of Object.entries(lock.files))assert.equal(hash(join(fresh,path)),expected,path);
assert.equal(readFileSync(join(fresh,'.agents/skills/miy-cli/SKILL.md'),'utf8'),readFileSync(join(fresh,'.claude/skills/miy-cli/SKILL.md'),'utf8'));
const normalizedHelp=text=>text.replace(/Usage: miy\.exe\b/g,'Usage: miy').replace(/\s+/g,' ').trim();
const manual = readFileSync(join(fresh, 'docs/CLI-REFERENCE.md'), 'utf8');
const reference = readFileSync(join(fresh, '.agents/skills/miy-cli/references/commands.md'), 'utf8');
assert.equal(readFileSync(join(fresh, '.claude/skills/miy-cli/references/commands.md'), 'utf8'), reference);
assert(manual.includes(reference));
const documented = new Map([...reference.matchAll(/^## miy (.+)\n\n```text\n([\s\S]*?)```/gm)]
  .map(([, command, help]) => [command, normalizedHelp(help)]));
for (const row of all.commands) {
  const actual = normalizedHelp(run(binary, [...row.command.split(' '), '--help'], fresh));
  assert.equal(normalizedHelp(row.help), actual, row.command);
  assert.equal(documented.get(row.command), actual, 'installed manual for ' + row.command);
}
for(const [file,skill]of [['AGENTS.md','.agents/skills/miy-cli/SKILL.md'],['CLAUDE.md','.claude/skills/miy-cli/SKILL.md'],['GEMINI.md','.agents/skills/miy-cli/SKILL.md']]){const text=readFileSync(join(fresh,file),'utf8');assert(text.includes(skill));assert(existsSync(join(fresh,skill)));}
fails(['app','deploy','--environment','prod'],fresh,CLI_EXIT.usage,/invalid_arguments/);
fails(['app','login'],fresh,CLI_EXIT.usage,/removed_command/);
ok('compact discovery and installed manuals cover actual visible commands; removed names and prod deploy are refused');
const updateGuide=cli(['describe','--topic','updates'],fresh);
assert(manual.includes(updateGuide.guide));
for(const client of ['.agents','.claude'])assert.equal(readFileSync(join(fresh,client,'skills/miy-cli/references/updating.md'),'utf8'),updateGuide.guide);
mkdirSync(env.MIY_CONFIG_DIR,{recursive:true});const configPath=join(env.MIY_CONFIG_DIR,'config.json'),savedConfig=existsSync(configPath)?readFileSync(configPath):null;
try{writeFileSync(configPath,'invalid configuration');await mcp(fresh);assert.equal(readFileSync(configPath,'utf8'),'invalid configuration');}
finally{if(savedConfig)writeFileSync(configPath,savedConfig);else rmSync(configPath);}
ok('MCP resources and prompts work offline and CLI guidance matches installed documents even with broken configuration');
const manualPath=join(fresh,'docs/CLI-REFERENCE.md'),oldBinary=hash(join(fresh,'.miy-tools/miy'+suffix));
writeFileSync(manualPath,'custom local notes');fails(['app','setup'],fresh,CLI_EXIT.environment,/cli_guidance_modified_or_conflict/);assert.equal(hash(join(fresh,'.miy-tools/miy'+suffix)),oldBinary);assert.equal(readFileSync(manualPath,'utf8'),'custom local notes');writeFileSync(manualPath,manual);
rmSync(join(fresh,'.claude/skills/miy-cli/references/commands.md'));app(['setup'],fresh);assert(existsSync(join(fresh,'.claude/skills/miy-cli/references/commands.md')));
const before=readFileSync(join(fresh,'miy.cli.json'));app(['setup'],fresh);assert.deepEqual(readFileSync(join(fresh,'miy.cli.json')),before);ok('setup rejects changed managed documents, restores missing guidance and is repeatable');

const existing = join(out, 'existing app');
app(['init', existing, '--id', 'existing-app', '--name', 'Existing app']);
const fingerprint = cwd => app(['check','--harness-only'],cwd).projectFingerprint;
assert.match(fingerprint(fresh),/^[0-9a-f]{64}$/);
assert.equal(fingerprint(fresh),initialized.mcpConfiguration.projectFingerprint);
assert.notEqual(fingerprint(existing),fingerprint(fresh));
const staleMcp = spawnSync(binary,['--output','json','mcp'],{
  cwd:fresh,env:{...env,MIY_APP_DIRECTORY:existing},input:'',encoding:'utf8',timeout:10000,
});
assert.equal(staleMcp.status,CLI_EXIT.conflict);
assert.match(staleMcp.stderr,/mcp_project_mismatch/);
assert.equal(staleMcp.stdout,'');
ok('different checkouts have separate directory fingerprints and a stale MCP binding fails before server access');
const gitIgnore=join(existing,'.gitignore'),dockerIgnore=join(existing,'.dockerignore');
for (const path of [gitIgnore,dockerIgnore]) rmSync(path);
app(['setup'],existing);
for(const path of ['.gitignore','.dockerignore']) {
  assert.equal(hash(join(existing,path)),hash(join(fresh,path)));
}
const sensitive=['.miy/context.json','.miy/app-instance.json','.miy/preview/private','.miy-tools/miy'+suffix,'.codex/config.toml','.mcp.json','.gemini/settings.json','.pi/mcp.json','.opencode/opencode.json','.kilo/kilo.json','.miy-tools/cline-mcp.json'];
run('git',['init','-q'],existing);
for (const path of sensitive) run('git',['check-ignore','-q','--',path],existing);
for (const path of [gitIgnore,dockerIgnore]) writeFileSync(path,'# keep\nlocal-path');
app(['setup'],existing);
for (const path of sensitive) run('git',['check-ignore','-q','--',path],existing);
for (const path of [gitIgnore,dockerIgnore]) assert(readFileSync(path,'utf8').startsWith('# keep\nlocal-path\n'));
const rules=readFileSync(dockerIgnore,'utf8').split('\n');
for(const path of ['.miy','.miy-tools','.git','.codex','.mcp.json','.gemini','.pi','.opencode','.kilo']) assert(rules.includes(path));
const ignoreHashes=[gitIgnore,dockerIgnore].map(hash);
app(['setup'],existing);
assert.deepEqual([gitIgnore,dockerIgnore].map(hash),ignoreHashes);
ok('release recovery recreates default ignore files and protects local state in existing projects without losing user rules');
const existingLockPath = join(existing, 'miy.cli.json');
const olderLock = JSON.parse(readFileSync(existingLockPath));
delete olderLock.guidanceVersion;
delete olderLock.templateVersion;
delete olderLock.files[apiGuide.apiGuide];
writeFileSync(existingLockPath, JSON.stringify(olderLock));
const existingApiGuide = join(existing, apiGuide.apiGuide);
rmSync(existingApiGuide);
const existingManifestPath = join(existing, 'manifest.json');
const existingManifest = JSON.parse(readFileSync(existingManifestPath));
delete existingManifest.apiContract;
writeFileSync(existingManifestPath, JSON.stringify(existingManifest));
const appFiles = ['manifest.json', 'src/main.rs', 'web/src/AppRoot.tsx', 'sdk/browser/index.ts'];
const appHashes = appFiles.map(path => hash(join(existing, path)));
const harnessBeforeUpdate = app(['check', '--harness-only'], existing);
const beforeUpdate = harnessBeforeUpdate.guidance;
assert(harnessBeforeUpdate.warnings.some(message => message.includes('app dev')));
assert.equal(beforeUpdate.setupRequired, true);
assert.equal(beforeUpdate.guidanceVersion, null);
assert.equal(beforeUpdate.templateVersion, null);
writeFileSync(existingApiGuide, 'Existing custom API notes');
fails(['app', 'setup'], existing, CLI_EXIT.environment, /cli_guidance_modified_or_conflict: docs\/API.md/);
assert.equal(readFileSync(existingApiGuide, 'utf8'), 'Existing custom API notes');
rmSync(existingApiGuide);
const updated = app(['setup'], existing).cliGuidance;
assert.deepEqual([...updated.trackedFiles].sort(),[...Object.keys(JSON.parse(readFileSync(join(existing,'miy.cli.json'))).files),'miy.cli.json'].sort());
assert.equal(updated.guidanceVersion, initialized.guidanceVersion);
assert.equal(updated.templateVersion, null);
assert.equal(app(['check', '--harness-only'], existing).guidance.setupRequired, false);
assert.equal(readFileSync(existingApiGuide, 'utf8'), apiGuide.apiGuidance);
assert.deepEqual(appFiles.map(path => hash(join(existing, path))), appHashes);
ok('existing guidance refresh installs the versioned API guide, preserves project files and rejects custom guide conflicts');

const stampedLock = JSON.parse(readFileSync(existingLockPath));
const originalTemplate = `sha256:${'a'.repeat(64)}`;
stampedLock.templateVersion = originalTemplate;
writeFileSync(existingLockPath, JSON.stringify(stampedLock));
assert.equal(app(['setup'], existing).cliGuidance.templateVersion, originalTemplate);
const afterRefresh = app(['check', '--harness-only'], existing).guidance;
assert.equal(afterRefresh.templateVersion, originalTemplate);
assert.equal(afterRefresh.availableTemplateVersion, initialized.templateVersion);
assert.equal(afterRefresh.setupRequired, false);
ok('refresh keeps original template provenance even when a different scaffold is available');
const codex=join(fresh,'.codex/config.toml'),claude=join(fresh,'.mcp.json'),pi=join(fresh,'.pi/mcp.json');
const customCodex=readFileSync(codex,'utf8')+'\n# user-owned setting preserved\n';writeFileSync(codex,customCodex);
const customClaude=JSON.parse(readFileSync(claude));customClaude.mcpServers.other={command:'other-mcp',env:{TOKEN:'synthetic-fixture-only'}};writeFileSync(claude,JSON.stringify(customClaude));
const gemini=join(fresh,'.gemini/settings.json');
const customGemini=JSON.parse(readFileSync(gemini));
assert.deepEqual(customGemini.mcpServers.miy_app,customClaude.mcpServers.miy_app);
customGemini.ui={theme:'Default'};
writeFileSync(gemini,JSON.stringify(customGemini));
const customPi=JSON.parse(readFileSync(pi));
const pin=customPi.mcpServers.miy_app;
assert.equal(pin.exposure,'direct');
assert.deepEqual(pin.args,['mcp']);
assert.equal(pin.env.MIY_APP_DIRECTORY,initialized.created);
assert.deepEqual(initialized.hermes.connect,['hermes','mcp','add','miy_app','--command',pin.command,'--env','MIY_APP_DIRECTORY='+initialized.created,'--args','mcp']);
for(const file of ['.gitignore','.dockerignore'])assert.match(readFileSync(join(fresh,file),'utf8'),/\.pi/);
const openCode=join(fresh,'.opencode/opencode.json'),kilo=join(fresh,'.kilo/kilo.json'),cline=join(fresh,'.miy-tools/cline-mcp.json');
const localServer={type:'local',command:[pin.command,'mcp'],environment:{MIY_APP_DIRECTORY:initialized.created}};
const clineEntry={type:'stdio',command:pin.command,args:['mcp'],env:localServer.environment};
assert.deepEqual(initialized.cline,{scope:'process',command:'cline',environment:{CLINE_MCP_SETTINGS_PATH:join(initialized.created,'.miy-tools/cline-mcp.json')}});
assert.deepEqual(JSON.parse(readFileSync(cline)),{mcpServers:{miy_app:clineEntry}});
for(const [file,container] of [[openCode,c=>c.mcp.servers],[kilo,c=>c.mcp]]){
 const settings=JSON.parse(readFileSync(file));
 assert.deepEqual(container(settings).miy_app,file===openCode?{...localServer,codemode:false}:localServer);
 if(file===openCode){
  const legacy=JSON.parse(readFileSync(file));
  delete container(legacy).miy_app.codemode;
  writeFileSync(file,JSON.stringify(legacy));
  assert.equal(app(['check','--harness-only'],fresh).guidance.setupRequired,true);
  app(['setup'],fresh);
  assert.deepEqual(JSON.parse(readFileSync(file)),settings);
 }
 container(settings).other={type:'local',command:['example'],environment:{TOKEN:'synthetic-fixture-only'}};
 settings.$schema='https://example.invalid/schema.json';
 writeFileSync(file,JSON.stringify(settings));
 const bad=JSON.parse(readFileSync(file));
 container(bad).miy_app.command=['custom','mcp'];
 writeFileSync(file,JSON.stringify(bad));
 const untouched=[codex,claude,pi,openCode,kilo,cline,join(fresh,'miy.cli.json')];
 const before=untouched.map(hash);
 fails(['app','setup'],fresh,CLI_EXIT.environment,/setup_failed/);
 assert.deepEqual(untouched.map(hash),before);
 assert.equal(app(['check','--harness-only'],fresh).guidance.mcpConfigurationValid,false);
 writeFileSync(file,JSON.stringify(settings));
 app(['setup'],fresh);
 assert.deepEqual(JSON.parse(readFileSync(file)),settings);
}
const protectedConfig=[codex,claude,openCode,kilo,cline,join(fresh,'miy.cli.json'),join(fresh,'.miy-tools/miy'+suffix)];
const originalHashes=protectedConfig.map(hash);
for(const bad of ['{private-invalid',JSON.stringify({mcpServers:{miy_app:{command:'unrelated'}}})]){
 writeFileSync(pi,bad);
 fails(['app','setup'],fresh,CLI_EXIT.environment,/setup_failed/);
 assert.equal(readFileSync(pi,'utf8'),bad);
 assert.deepEqual(protectedConfig.map(hash),originalHashes);
}
customPi.mcpServers.other=customClaude.mcpServers.other;
writeFileSync(pi,JSON.stringify(customPi));
if(process.platform!=='win32')for(const path of [codex,claude,pi])chmodSync(path,0o600);
const clients=app(['setup'],fresh);
assert.deepEqual(clients.configured,['Codex','Claude Code','Gemini CLI','Pi','OpenCode v2','Kilo']);
assert.deepEqual(clients.cline,initialized.cline);
assert.deepEqual(JSON.parse(readFileSync(cline)),{mcpServers:{miy_app:clineEntry}});
assert.equal(clients.globalSettingsChanged,false);
assert.deepEqual(JSON.parse(readFileSync(gemini)),customGemini);
assert(!JSON.stringify(clients).includes('synthetic-fixture-only'));
assert.equal(readFileSync(codex,'utf8'),customCodex);
assert.deepEqual(JSON.parse(readFileSync(claude)).mcpServers.other,customClaude.mcpServers.other);
assert.deepEqual(JSON.parse(readFileSync(claude)).mcpServers.miy_app.args,['mcp']);
assert.deepEqual(JSON.parse(readFileSync(pi)),customPi);
if(process.platform!=='win32')for(const path of [codex,claude,pi,openCode,kilo,cline])assert.equal(statSync(path).mode&0o777,0o600);
ok('Project MCP setup preserves unrelated private entries, fails atomically and scopes Cline and Hermes to the selected app');
// A tools-only refresh and an SDK migration exercise different commands.
// Require the caller's actual baseline for each, including the installed project binary.
if (process.env.MIY_PREVIOUS_CLI) {
 const tooling=join(out,'previous-tooling');
 run(process.env.MIY_PREVIOUS_CLI,['app','init',tooling,'--id','tooling-probe','--name','Previous tooling']);
 const toolingBundle=readFileSync(join(tooling,'miy.bundle.json'));
 const local=join(tooling,'.miy-tools/miy'+suffix);
 assert.equal(JSON.parse(toolingBundle).bundleVersion,bundle.bundleVersion,'MIY_PREVIOUS_CLI must use the same SDK bundle');
 const prior=run(local,['--version'],tooling).trim();
 assert.notEqual(prior,'miy '+summary.cliVersion,'MIY_PREVIOUS_CLI must be a different CLI version');
 const before=app(['check','--harness-only'],tooling).guidance;
 assert.equal(before.upgradeRequired,false);
 assert.equal(before.setupRequired,true);
 assert.equal(before.nextCommand,'miy app setup');
 const business=join(tooling,'src/main.rs');writeFileSync(business,readFileSync(business,'utf8')+'\n// uncommitted business work must survive tooling setup\n');const businessHash=hash(business);
 const configured=app(['setup'],tooling);assert.equal(configured.authenticationChanged,false);assert.equal(configured.agentRestartRequired,true);
 assert.deepEqual(readFileSync(join(tooling,'miy.bundle.json')),toolingBundle);assert.equal(hash(business),businessHash);
 assert.equal(run(local,['--version'],tooling),`miy ${summary.cliVersion}\n`);
 assert.equal(app(['check','--harness-only'],tooling).guidance.setupRequired,false);
 await mcp(tooling);
 ok(`${prior} → miy ${summary.cliVersion} setup refreshes project MCP and preserves the SDK and uncommitted changes`);
} else console.log('SKIP tooling refresh: set MIY_PREVIOUS_CLI to an older CLI with the same SDK bundle');
if (process.env.MIY_PREVIOUS_BUNDLE_CLI) {
 const old=join(out,'previous');
 run(process.env.MIY_PREVIOUS_BUNDLE_CLI,['app','init',old,'--id','upgrade-probe','--name','Previous bundle']);
 const oldLock=JSON.parse(readFileSync(join(old,'miy.bundle.json')));
 assert.notEqual(oldLock.bundleVersion,bundle.bundleVersion,'MIY_PREVIOUS_BUNDLE_CLI must contain a different SDK bundle');
 // A recording app may already declare microphone access before updating its CLI.
 // The global check must still identify the correct upgrade path and preserve the declaration.
 const recordPath=join(old,'manifest.json');
 const recording=JSON.parse(readFileSync(recordPath));
 recording.requestedPermissions=[...new Set([...(recording.requestedPermissions ?? []),'frame:microphone'])];
 writeFileSync(recordPath,JSON.stringify(recording,null,2)+'\n');
 writeFileSync(join(old,'src/main.rs'),readFileSync(join(old,'src/main.rs'),'utf8')+'\n// business change must survive upgrade\n');
 writeFileSync(join(old,'migrations/0002_preserved.sql'),'-- existing applied bytes\r\nCREATE TABLE app.preserved(id integer);\r\n');
 mkdirSync(join(old,'platform-components/custom'),{recursive:true});writeFileSync(join(old,'platform-components/custom/source.ts'),'export const business = "preserve";\n');
 // Component defaults are part of the new bundle; installed component bytes
 // and application SQL remain unchanged until an explicit component update.
 const preserved=['src/main.rs','web/src/AppRoot.tsx','manifest.json','Cargo.toml','package.json','pnpm-lock.yaml','tsconfig.json','migrations/0001_initial.sql','migrations/0002_preserved.sql','platform-components/custom/source.ts'];
 const previousCargo=cargoPackages(readFileSync(join(old,'Cargo.lock'),'utf8'));
 const hashes=preserved.map(path=>hash(join(old,path)));
 run('git',['init'],old);run('git',['add','.'],old);run('git',['-c','user.name=MIY regression','-c','user.email=fixture@localhost','commit','-m','Preserved application fixture'],old);
 fails(['app','setup'],old,CLI_EXIT.environment,/bundle_version_mismatch/);
 const older=app(['check','--harness-only'],old);
 assert.equal(older.guidance.upgradeRequired,true);
 assert.equal(older.guidance.setupRequired,false);
 assert.equal(older.guidance.nextCommand,'miy app upgrade');
 assert.equal(older.guidance.bundleVersion,oldLock.bundleVersion);
 assert.equal(older.guidance.availableBundleVersion,bundle.bundleVersion);
 assert(!older.warnings.join().includes('miy app setup'));
 const oldManual=readFileSync(join(old,'docs/CLI-REFERENCE.md')),oldExecutable=hash(join(old,'.miy-tools/miy'+suffix));
 writeFileSync(join(old,'docs/CLI-REFERENCE.md'),'custom managed document');run('git',['add','.'],old);run('git',['-c','user.name=MIY regression','-c','user.email=fixture@localhost','commit','-m','Conflict fixture'],old);
 fails(['app','upgrade'],old,CLI_EXIT.environment,/cli_guidance_modified_or_conflict/);assert.equal(hash(join(old,'.miy-tools/miy'+suffix)),oldExecutable);assert.deepEqual(JSON.parse(readFileSync(join(old,'miy.bundle.json'))),oldLock);
 writeFileSync(join(old,'docs/CLI-REFERENCE.md'),oldManual);run('git',['add','.'],old);run('git',['-c','user.name=MIY regression','-c','user.email=fixture@localhost','commit','-m','Restore managed document'],old);
 const upgraded=app(['upgrade'],old);assert.equal(upgraded.bundleVersion,bundle.bundleVersion);assert.deepEqual(preserved.map(path=>hash(join(old,path))),hashes);
 const updatedCargo=cargoPackages(readFileSync(join(old,'Cargo.lock'),'utf8')),updatedKeys=new Set(updatedCargo.map(cargoKey));
 for(const row of previousCargo)if(row.name!=='miy-app-sdk'||row.source)assert(updatedKeys.has(cargoKey(row)),`existing Cargo package changed: ${row.name} ${row.version}`);
 const sdkVersion=readFileSync(join(fresh,'sdk/rust/Cargo.toml'),'utf8').match(/^version\s*=\s*"([^"]+)"/m)?.[1];assert(sdkVersion);
 assert(updatedCargo.some(row=>row.name==='miy-app-sdk'&&!row.source&&row.version===sdkVersion),'SDK lock version must match the upgraded protected SDK');
 for(const [path,expected]of Object.entries(bundle.protectedFiles))assert.equal(hash(join(old,path)),expected,path);
 assert.equal(run(join(old,'.miy-tools/miy'+suffix),['--version'],old),`miy ${summary.cliVersion}\n`);await mcp(old);
 const localAfterUpgrade=run(join(old,'.miy-tools/miy'+suffix),['--output','json','app','check','--harness-only'],old);
 assert.equal(JSON.parse(localAfterUpgrade).data.guidance.upgradeRequired,false);
 const backup=resolve(old,upgraded.backup||upgraded.transaction?.backup);
 assert(existsSync(join(backup,'manifest.json')));
 ok(`explicit ${oldLock.bundleVersion} → ${bundle.bundleVersion} upgrade preserves business, CRLF SQL, components and existing dependency versions; SDK lock migration is explicit and conflicts preserve old executable`);
}else console.log('SKIP SDK upgrade: set MIY_PREVIOUS_BUNDLE_CLI to a CLI with an earlier SDK bundle');
writeFileSync(join(out,'result.json'),JSON.stringify({cliVersion:summary.cliVersion,bundleVersion:bundle.bundleVersion,checks,registeredApps:0},null,2));console.log('Evidence: '+out);
