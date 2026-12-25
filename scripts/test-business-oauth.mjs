// Only test-site-brand.py starts this loopback-only Keycloak/Core scenario.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createHash, randomBytes, randomUUID } from "node:crypto";
import { chromium } from "@playwright/test";

const root = process.argv[2];
const settings = JSON.parse(await readFile(root + "/server.json", "utf8"));
for (const origin of [settings.origin, settings.consoleOrigin]) assert.match(origin, /^http:\/\/127\.0\.0\.1:\d+$/);
assert.equal(settings.siteBrandDir, root + "/customer");
const issuer = settings.consoleOrigin + "/identity/realms/miy";
const mcp = settings.origin + "/mcp/business";
const rest = settings.origin + "/api/v1/business";
const client = "test-mcp";
const callback = settings.origin + "/oauth-test";
const scope = "miy.business.read miy.business.write miy.business.files";
let stage = "metadata";
const browser = await chromium.launch();
try {
  const auth = await (await fetch(issuer + "/.well-known/openid-configuration")).json();
  assert.equal(auth.issuer, issuer);
  assert.equal(new URL(auth.token_endpoint).origin, settings.consoleOrigin);
  assert.equal(new URL(auth.authorization_endpoint).origin, settings.consoleOrigin);
  const resource = settings.origin + "/.well-known/oauth-protected-resource/mcp/business";
  const info = await (await fetch(resource)).json();
  assert.equal(info.resource, mcp);
  assert.deepEqual(info.authorization_servers, [issuer]);
  const unauthenticated = await fetch(mcp, {method:"POST"});
  assert.equal(unauthenticated.status, 401);
  assert(unauthenticated.headers.get("www-authenticate").includes(resource));
  stage = "service token";
  const token = async params => (await fetch(auth.token_endpoint, {
    method:"POST", body:new URLSearchParams(params), redirect:"error",
  })).json();
  const service = await token({client_id:"test-api", grant_type:"client_credentials",
    client_secret:(await readFile(root + "/service.key","utf8")).trim(), scope, resource:rest});
  assert(service.access_token);
  const rpc = (access, endpoint = mcp, name = "search_capabilities", args = {}) => fetch(endpoint, {method:"POST",
    headers: {Authorization:"Bearer " + access, accept:"application/json, text/event-stream",
      "content-type":"application/json","MCP-Protocol-Version":"2025-11-25"},
    body:JSON.stringify({jsonrpc:"2.0",id:1,method:name ? "tools/call":"tools/list",params:name ? {name,arguments:args}:{}})});
  const search = access => fetch(rest + "/search_capabilities", {method:"POST",redirect:"error",
    headers: {Authorization:"Bearer " + access, "content-type":"application/json"},body:"{}"});
  stage = "service search";
  const empty = await search(service.access_token);
  stage += " " + empty.status;
  assert.equal(empty.status,200);
  assert.equal((await empty.json()).total,0);
  stage = "service separation";
  assert.equal((await rpc(service.access_token)).status,401);
  stage = "OAuth approval";
  const authorize = async requested => {
    const verifier = randomBytes(36).toString("base64url");
    const state = randomBytes(18).toString("hex");
    const query = new URLSearchParams({client_id:client,scope:"openid " + requested,resource:mcp,
      redirect_uri:callback,response_type:"code",state,code_challenge_method:"S256",
      code_challenge:createHash("sha256").update(verifier).digest("base64url")});
    const page = await browser.newPage();
    page.setDefaultTimeout(10000);
    await page.route(callback + "**",route=>route.fulfill({body:"Returned"}));
    await page.goto(auth.authorization_endpoint + "?" + query);
    assert.equal(new URL(page.url()).origin,settings.consoleOrigin);
    await page.locator("#username").fill("admin");
    await page.locator("#password").fill(JSON.parse(await readFile(root + "/credentials.json","utf8")).admin);
    await page.locator("#kc-login").click();
    stage = "consent";
    if (new URL(page.url()).origin === settings.consoleOrigin) await page.locator('[name="accept"]').click();
    await page.waitForURL(url=>url.origin === settings.origin && url.pathname==="/oauth-test");
    const out = new URL(page.url()).searchParams;
    assert.equal(out.get("state"),state);
    assert(out.get("code"));
    stage = "code exchange";
    const agent = await token({client_id:client,grant_type:"authorization_code",code:out.get("code"),
      redirect_uri:callback,code_verifier:verifier,resource:mcp});
    assert(agent.access_token);
    return {agent,page};
  };
  const {agent, page} = await authorize(scope);
  stage = "agent audience";
  assert.equal((await rpc(agent.access_token,settings.origin + "/mcp")).status,401);
  assert.equal((await search(agent.access_token)).status,401);
  const result = await rpc(agent.access_token);
  stage = "business MCP " + result.status;
  assert.equal(result.status,200);
  assert.equal((await result.json()).result.structuredContent.total,0);
  stage = "tool OAuth descriptors";
  const listed = await (await rpc(agent.access_token, mcp, null)).json();
  assert.equal(listed.result.tools.length, 10);
  for (const tool of listed.result.tools) {
    const changes = ["commit_change", "prepare_change", "get_operation_status"].includes(tool.name);
    const scopes = ["miy.business.read"];
    if (changes) scopes.push("miy.business.write");
    if (tool.name === "get_file_link") scopes.push("miy.business.files");
    assert.deepEqual(tool._meta.securitySchemes, [{type:"oauth2",scopes}]);
    assert.equal(tool.annotations.destructiveHint, tool.name === "commit_change");
  }
  const limited = await authorize("miy.business.read");
  await limited.page.close();
  stage = "original user session";
  const signIn = async origin => {
    await page.goto(origin + "/auth/login?prompt=none");
    await page.waitForURL(url => url.origin === origin && !url.pathname.startsWith("/auth"));
    const who = await page.request.get(origin + "/api/v1/me");
    stage += " " + who.status();
    assert.equal(who.status(), 200);
    const { csrf } = await who.json();
    return async (method, path, data, expected=200) => {
      const response = await page.request.fetch(origin + "/api/v1/" + path, {
        method, headers:{origin, "x-miy-csrf":csrf}, data,
      });
      stage += " " + response.status();
      assert.equal(response.status(), expected);
      return expected === 204 ? {} : response.json();
    };
  };
  const admin = await signIn(settings.consoleOrigin);
  const portal = await signIn(settings.origin);
  stage = "admin approval";
  const home = await admin("GET", "business-admin");
  const source = home.apps.find(a => a.name==="fixture" && a.environment==="dev");
  const parts = source.resources.find(r=>r.name==="parts");
  const approval = {installationId:source.installationId,releaseId:source.releaseId,resource:parts.name,
    label:"Temporary integration",contractHash:parts.hash,fields:["name","quantity"],
    operations:["create","search","get","update","attach","download","files"]};
  const machine = await admin("POST","business-admin/connections",{
    ...approval,channel:"service",client:"test-api",serviceSubject:process.argv[3],
    expiresAt:new Date(Date.now()+3600000).toISOString()});
  const serviceId=machine.connectionId;
  const invoke = async (op,data,expected,headers={}) => {
    const response = await fetch(rest+"/invoke/"+serviceId+"/"+op,{method:"POST",redirect:"error",
      headers:{authorization:"Bearer "+service.access_token,"content-type":"application/json",...headers},body:JSON.stringify(data)});
    stage += " " + op + "=" + response.status;
    assert.equal(response.status,expected);
    const reply=await response.json();
    if(reply.revision) assert.equal(response.headers.get("etag"),'"'+reply.revision+'"');
    return reply;
  };
  const docs=await (await fetch(rest+"/openapi.json",{headers:{authorization:"Bearer "+service.access_token}})).json();
  assert(docs.paths["/invoke/"+serviceId+"/create"]);
  assert(!docs.paths["/invoke/"+serviceId+"/delete"]);
  const readOp=docs.paths["/invoke/"+serviceId+"/get"].post;
  assert.deepEqual(Object.keys(readOp.responses["200"].content["application/json"].schema.properties.data.properties).sort(),["name","quantity"]);
  assert(docs.paths["/uploads/"+serviceId].put);
  assert(docs.paths["/files/{ticket}"].get);
  const editOp=docs.paths["/invoke/"+serviceId+"/update"].post;
  assert.deepEqual(editOp.parameters.map(p=>p.name),["Idempotency-Key","If-Match"]);
  assert(!editOp.requestBody.content["application/json"].schema.properties.revision);
  assert(!editOp.requestBody.content["application/json"].schema.properties.requestId);
  const filtered=await fetch(rest+"/openapi.json?connectionId="+randomUUID(),{headers:{authorization:"Bearer "+service.access_token}});
  assert.equal(filtered.status,403);
  stage = "service idempotency";
  const values={name:"Synthetic", quantity:2};
  await invoke("create",{values},400);
  const key={"idempotency-key":randomUUID()};
  const {id} = await invoke("create",{values},200,key);
  const again=await invoke("create",{values},200,key);
  assert.equal(again.id,id);
  assert.equal(again.replayed,true);
  stage = "MCP user link";
  const {connectionId}=await admin("POST","business-admin/connections",{...approval, channel:"agent",client,
    operations:["get","update","search","files","download"],recordIds:[id]});
  const call = async (tool, args={}, fail=false) => {
    const response=await rpc(agent.access_token,mcp,tool,args);
    stage += " " + tool + "=" + response.status;
    assert.equal(response.status,200);
    const result=(await response.json()).result;
    assert.equal(!!result.isError,fail);
    return result.structuredContent;
  };
  assert.equal((await call("search_capabilities")).total,0);
  const personal = await portal("POST","me/business",{connectionId,operations:["get","search","update","files","download"],fields:["quantity"]});
  assert.equal((await call("search_capabilities")).total,1);
  stage="MCP filtered read and write";
  const read={connectionId,input:{id}};
  assert.deepEqual((await call("get_record",read)).data,{quantity:2});
  const other=await invoke("create",{values},200,{"idempotency-key":randomUUID()});
  await call("get_record",{connectionId,input:{id:other.id}},true);
  const rows=await call("search_records",{connectionId,input:{}});
  assert.equal(rows.items.length,1);
  await call("search_records",{connectionId,input:{filter:{name:values.name}}},true);
  const input={id,revision:1,requestId:randomUUID(),values:{quantity:3}};
  const update={connectionId,operation:"update",input};
  stage = "scope challenge";
  const restricted = async (name, args) => (await (await rpc(limited.agent.access_token, mcp, name, args)).json()).result;
  assert.equal((await restricted("get_record", read)).structuredContent.data.quantity, 2);
  for (const [name, args, needed] of [
    ["prepare_change",update,"miy.business.write"],
    ["get_file_link",{connectionId,input:{id, version:1}},"miy.business.files"],
  ]) {
    const error = await restricted(name, args);
    assert(error.isError);
    const [challenge] = error._meta["mcp/www_authenticate"];
    assert(challenge.includes('resource_metadata="' + resource + '"'));
    assert(challenge.includes('error="insufficient_scope"'));
    assert(challenge.includes('scope="miy.business.read ' + needed + '"'));
  }
  // The administrator and user have not authorized deletion. A new OAuth
  // login cannot make it valid. Do not suggest a scope upgrade in that case.
  const forbidden = await restricted("prepare_change", {
    connectionId,operation:"delete",input:{id,revision:1,requestId:randomUUID()},
  });
  assert(forbidden.isError && !forbidden._meta?.["mcp/www_authenticate"]);
  console.log("PASS remote OAuth tool descriptors, scope upgrades and independent connection denials");
  const plan=await call("prepare_change",update);
  assert.equal(plan.status,"prepared");
  assert.equal((await invoke("get",{id},200)).data.quantity,2);
  // A separate, fully approved login for the same client and user can
  // read and prepare its own changes, but cannot finalize this receipt.
  const otherSession = await authorize(scope);
  const fromOtherSession = async (name, args) => {
    const response = await rpc(otherSession.agent.access_token, mcp, name, args);
    assert.equal(response.status, 200);
    return (await response.json()).result;
  };
  stage = "independent login for same agent";
  assert.equal((await fromOtherSession("get_record",read)).structuredContent.data.quantity,2);
  const independent = await fromOtherSession("prepare_change",update);
  assert.equal(independent.structuredContent.status,"prepared");
  assert.notEqual(independent.structuredContent.changeId,plan.changeId);
  const crossSession = await fromOtherSession("commit_change",{...update,changeId:plan.changeId});
  assert.equal(crossSession.isError,true);
  assert.equal((await invoke("get",{id},200)).data.quantity,2);
  stage = "rotate access token in original session";
  const rotated = await token({client_id:client,grant_type:"refresh_token",refresh_token:agent.refresh_token,resource:mcp});
  assert(rotated.access_token && rotated.refresh_token && rotated.access_token !== agent.access_token);
  Object.assign(agent, rotated);
  const submitted=await call("commit_change",{...update,changeId:plan.changeId});
  assert.equal(submitted.revision,2);
  // The provider's durable request result remains deduplicated after a
  // new login. Only the short-lived preparation belongs to a single login.
  const retried = await fromOtherSession("commit_change",{...update,changeId:independent.structuredContent.changeId});
  assert.equal(retried.structuredContent.status,"succeeded");
  assert.equal(retried.structuredContent.revision,2);
  assert.equal(retried.structuredContent.replayed,true);
  await otherSession.page.close();
  console.log("PASS same-client login isolation, token refresh and one durable change across two approved sessions");
  assert.equal((await call("get_operation_status",update)).status,"succeeded");
  assert.equal((await invoke("get",{id},200)).data.quantity,3);
  await invoke("update",{id,values:{quantity:4}},412,{"if-match":'"1"',"idempotency-key":randomUUID()});
  stage = "service attachment";
  const document=Buffer.from("Synthetic document revision");
  const digest=createHash("sha256").update(document).digest("hex");
  const upload=await fetch(rest+"/uploads/"+serviceId+"?recordId="+id+"&name="+encodeURIComponent("도면.txt"),{
    method:"PUT",body:document,redirect:"error",
    headers:{authorization:"Bearer "+service.access_token,"content-type":"application/octet-stream",
      "x-content-sha256":digest,"idempotency-key":randomUUID(),"if-match":'"2"'}});
  stage+=" "+upload.status;
  assert.equal(upload.status,200);
  const {fileId,sha256}=await upload.json();
  assert.equal(sha256,digest);
  const attached=await invoke("attach",{id,fileId},200,{"idempotency-key":randomUUID(),"if-match":'"2"'});
  assert.equal(attached.fileVersion,1);
  const fileView=await call("list_file_versions",read);
  assert.equal(fileView.items[0].sha256,digest);
  const serviceLink=await invoke("download",{id,version:1},200);
  assert.equal(new URL(serviceLink.url).origin,settings.origin);
  const content=await fetch(serviceLink.url,{headers:{authorization:"Bearer "+service.access_token},redirect:"error"});
  assert(content.ok);
  assert.deepEqual(Buffer.from(await content.arrayBuffer()),document);
  const link=await call("get_file_link",{connectionId,input:{id,version:1}});
  stage="agent browser file handoff";
  await signIn(settings.devPortalOrigin);
  const handoff=new URL(link.url);
  assert.equal(handoff.origin,settings.devPortalOrigin);
  assert.equal(handoff.pathname,"/business/download");
  // A cross-site link opens a portal destination. It never sends
  // the agent credential to the browser.
  await page.goto(settings.origin+"/");
  await page.evaluate(href=>{
    const a=document.createElement("a");a.href=href;a.id="handoff";a.textContent="download";document.body.prepend(a);
  },link.url);
  await page.locator("#handoff").click();
  await page.locator(".biz-download bdi").waitFor({timeout:10000});
  assert.equal(await page.locator(".biz-download bdi").innerText(),"도면.txt");
  const [download]=await Promise.all([page.waitForEvent("download",{timeout:10000}),page.locator(".biz-download button").click()]);
  assert.equal(download.suggestedFilename(),"도면.txt");
  assert.deepEqual(await readFile(await download.path()),document);
  await download.delete();
  stage="connection revocations";
  await portal("DELETE","me/business/"+personal.id,undefined,204);
  await call("get_record",read,true);
  await page.reload();
  await page.locator(".biz-download [role=alert]").waitFor({timeout:10000});
  console.log("PASS projected OpenAPI, service upload and attachment, MCP file versions and authenticated Chromium download, revoked link");
  await admin("DELETE","business-admin/connections/"+serviceId,undefined,204);
  await invoke("get",{id},403);
  console.log("PASS authorized inbound REST and MCP use one provider, role and row filters, revisions, idempotent writes and live revocation");
  const codexCallback = settings.origin + "/auth/callback";
  // The gateway normally receives its own callback. Inspect only the redirect
  // with this browser's SSO context, never pass its code to the portal handler.
  const codexSignIn = async () => {
    stage = "Codex session";
    const pkce = randomBytes(36).toString("base64url");
    const nonce = randomBytes(28).toString("base64url");
    const sessionState = randomBytes(18).toString("hex");
    const login = new URLSearchParams({client_id:"miy-codex-web",scope:"openid",nonce,
      redirect_uri:codexCallback,response_type:"code",state:sessionState,code_challenge_method:"S256",
      code_challenge:createHash("sha256").update(pkce).digest("base64url"),prompt:"none"});
    const back = await page.request.get(auth.authorization_endpoint + "?" + login, {maxRedirects:0});
    stage += " redirect " + back.status();
    assert.equal(back.status(),302);
    const redirect = new URL(back.headers().location);
    assert.equal(redirect.origin + redirect.pathname,codexCallback);
    const reply = redirect.searchParams;
    assert.equal(reply.get("state"),sessionState);
    assert(reply.get("code"));
    stage = "Codex exchange";
    const codex = await token({client_id:"miy-codex-web",grant_type:"authorization_code",code:reply.get("code"),
      redirect_uri:codexCallback,code_verifier:pkce});
    assert(codex.id_token);
    stage = "Codex original authentication time";
    const {auth_time, iat} = JSON.parse(Buffer.from(codex.id_token.split(".")[1], "base64url"));
    assert(Number.isSafeInteger(auth_time) && auth_time > 0 && auth_time <= iat);
    return {codex,nonce};
  };
  const {codex,nonce} = await codexSignIn();
  const proof = randomBytes(32).toString("hex");
  const gateway = async (route, data, expected) => {
    const result = await fetch(settings.consoleOrigin + "/auth/codex/" + route,{
      method:"POST",redirect:"error",body:JSON.stringify(data),headers:{"content-type":"application/json"}});
    stage+= " " + route + "=" + result.status;
    assert.equal(result.status,expected);
    return result.status===204 ? null : result.json();
  };
  stage = "Codex binding";
  const binding = {proof,nonce,token:codex.id_token};
  await gateway("bind",{...binding,nonce:"different"},401);
  const {subject}=await gateway("bind",binding,200);
  await gateway("bind",{...binding,proof:randomBytes(32).toString("hex")},401);
  await gateway("check",{proof,subject,activity:true},204);
  await gateway("check",{proof,subject:"different"},401);
  stage = "revocation";
  const goodbye = await fetch(auth.end_session_endpoint,{
    method:"POST",body:new URLSearchParams({client_id:client,refresh_token:agent.refresh_token})});
  assert(goodbye.ok);
  assert.equal((await rpc(agent.access_token)).status,401);
  stage = "Codex backchannel revocation";
  await gateway("check",{proof,subject},401);
  assert.equal((await page.request.get(settings.consoleOrigin+"/api/v1/me")).status(),401);
  assert.equal((await page.request.get(settings.origin+"/api/v1/me")).status(),401);
  // For this reason alone the gateway ends the sign-in at the provider, too.
  const {error} = await gateway("bind",{...binding,proof:randomBytes(32).toString("hex")},401);
  assert.equal(error.code,"sso_session_ended");
  stage = "sign-in form after the end";
  const form = async () => {
    await page.goto(settings.origin + "/auth/login");
    await page.locator("#password").waitFor();
  };
  await form();
  await page.locator("#username").fill("admin");
  await page.locator("#password").fill(JSON.parse(await readFile(root + "/credentials.json","utf8")).admin);
  await page.locator("#kc-login").click();
  await page.waitForURL(url => url.origin === settings.origin && !url.pathname.startsWith("/auth"));
  assert.equal((await page.request.get(settings.origin+"/api/v1/me")).status(),200);
  const renewed = await codexSignIn();
  stage = "sign-out by the gateway";
  const gone = await fetch(auth.end_session_endpoint,{
    method:"POST",body:new URLSearchParams({client_id:"miy-codex-web",refresh_token:renewed.codex.refresh_token})});
  assert.equal(gone.status,204);
  assert.equal((await page.request.get(settings.origin+"/api/v1/me")).status(),401);
  await form();
  console.log("PASS signed Web Codex identity, nonce, duplicate binding, wrong subject, browser session revocation and new sign-in");
  console.log("PASS real PKCE, approval, audience separation, service identity, MCP and logout");
} catch {
  console.error("FAIL disposable business OAuth at " + stage);
  process.exitCode = 1;
} finally {
  await browser.close();
}
