#!/usr/bin/env python3
"""Idempotently apply this validation realm's clients/scopes using Admin API."""
import argparse,ipaddress,json,os,ssl,urllib.request,urllib.parse
from pathlib import Path
from server_addresses import canonical_origin
parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument('--previous-origin', help='Previous portal origin when moving the development and business audiences')
scope=parser.add_mutually_exclusive_group()
scope.add_argument('--platform-access-only', action='store_true',
                    help='Add business resource clients, their OAuth scopes and browser revocation without changing users, roles or login policy')
scope.add_argument('--site-brand-only', action='store_true',
                    help='Attach the installed login theme only, preserving a custom theme and all client settings')
args=parser.parse_args()
if (args.site_brand_only or args.platform_access_only) and args.previous_origin:
 parser.error('Apply partial updates separately from origin changes')
previous_origin=canonical_origin(args.previous_origin, True) if args.previous_origin else None
root=Path(__file__).resolve().parent.parent
local=Path(os.getenv('MIY_STATE_DIR',str(root/'.local'))).resolve()
secrets=json.loads((local/'credentials.json').read_text())
realm=json.loads((local/'realm.json').read_text())
settings=json.loads((local/'server.json').read_text())
# Reject stale generated clients before making an administrative request. Keep
# the realm, existing miy-web client and user subjects; only its exact approved
# redirect/logout origins expand to the three browser purposes. Web origins stay
# portal+console: the confidential client exchanges codes on the server.
origins=[settings['origin'],settings.get('consoleOrigin'),settings.get('devPortalOrigin')]
if not all(origins) or len(set(origins))!=3:
 raise SystemExit('Identity requires distinct portal, console and dev portal origins; rerun bootstrap')
web=next((client for client in realm['clients'] if client['clientId']=='miy-web'),None)
if (not web or web['redirectUris']!=[value+'/auth/callback' for value in origins]
    or web['webOrigins']!=origins[:2]
    or web['attributes']['post.logout.redirect.uris']!='##'.join(value+'/' for value in origins)):
 raise SystemExit('Generated identity client does not match the three exact configured origins')
web['attributes'].update({'backchannel.logout.url':settings['consoleOrigin']+'/auth/backchannel',
                          'backchannel.logout.session.required':'true'})
# Administrative credentials only cross a loopback connection. The public
# issuer stays canonical even when the application's realm permits HTTP.
origin=settings['identityAdminUrl']
endpoint=urllib.parse.urlsplit(origin)
if endpoint.scheme not in ('http','https') or not endpoint.hostname or not ipaddress.ip_address(endpoint.hostname).is_loopback:
 raise SystemExit('Identity administration must use a loopback endpoint')
class NoRedirect(urllib.request.HTTPRedirectHandler):
 def redirect_request(self,req,fp,code,msg,headers,newurl):return None
handlers=[urllib.request.ProxyHandler({}),NoRedirect()]
if endpoint.scheme=='https':
 handlers.append(urllib.request.HTTPSHandler(context=ssl.create_default_context(cafile=settings.get('caFile'))))
opener=urllib.request.build_opener(*handlers)
form=urllib.parse.urlencode({'client_id':'admin-cli','grant_type':'password','username':'bootstrap','password':secrets['identity_admin']}).encode()
token=json.load(opener.open(urllib.request.Request(origin+'/realms/master/protocol/openid-connect/token',data=form),timeout=15))['access_token']
def call(path,method='GET',body=None):
 r=urllib.request.Request(origin+'/admin/realms/miy'+path,method=method,headers={'Authorization':'Bearer '+token,'Content-Type':'application/json'},data=json.dumps(body).encode() if body is not None else None)
 with opener.open(r,timeout=15) as response:
  data=response.read();return json.loads(data) if data else None
if args.platform_access_only:
 from business_identity import upgrade_access
 upgrade_access(call,realm,web,settings['origin'])
 print('Platform access configuration verified.')
 raise SystemExit(0)
if args.site_brand_only:
 # A realm import cannot change the theme on an existing installation. Check
 # the actual running IdP before selecting the theme. No client/user writes.
 selected=call('').get('loginTheme')
 if selected not in (None, '', 'keycloak', 'keycloak.v2', 'miy'):
  raise SystemExit('Keeping the existing custom login theme. No changes made.')
 request=urllib.request.Request(origin+'/admin/serverinfo',headers={'Authorization':'Bearer '+token})
 with opener.open(request,timeout=15) as response:
  themes=json.load(response).get('themes',{}).get('login',[])
 if not any(theme.get('name')=='miy' for theme in themes):
  raise SystemExit('Login theme not installed. Mount packages/site-brand/theme in Keycloak first.')
 if selected!='miy':
  call('', 'PUT', {'loginTheme':'miy'})
  if call('').get('loginTheme')!='miy':
   raise SystemExit('Login theme selection was not confirmed')
 print('Site login theme ready.' if selected!='miy' else 'Site login theme already selected.')
 raise SystemExit(0)

existing_clients={x['clientId']:x for x in call('/clients')}
audience_updates=[]
if previous_origin and previous_origin!=settings['origin']:
 from business_identity import plan_origin_change
 try:
  remap,audience_updates=plan_origin_change(call,existing_clients,previous_origin,settings['origin'])
 except ValueError as problem:
  raise SystemExit(str(problem)) from None
 existing_clients.update(remap)

# Imports do not update existing realms. Replace a stale frontendUrl too, while
# retaining unrelated attributes and every realm/user/client subject.
current_realm=call('')
# Sign-in protections: fill in what an existing realm lacks and keep an
# operator's own lockout numbers, password policy or languages.
protections={}
if not current_realm.get('bruteForceProtected'):
 protections.update({key:realm[key] for key in ['bruteForceProtected','permanentLockout','failureFactor','waitIncrementSeconds',
  'maxFailureWaitSeconds','maxDeltaTimeSeconds','quickLoginCheckMilliSeconds','minimumQuickLoginWaitSeconds'] if key in realm})
if not current_realm.get('passwordPolicy') and realm.get('passwordPolicy'):
 protections['passwordPolicy']=realm['passwordPolicy']
if not current_realm.get('internationalizationEnabled'):
 protections.update({key:realm[key] for key in ['internationalizationEnabled','supportedLocales','defaultLocale'] if key in realm})
call('', 'PUT', {'sslRequired':realm['sslRequired'], 'attributes':{
 **current_realm.get('attributes',{}), 'frontendUrl':settings['consoleOrigin']+'/identity'}, **protections})
existing={x['name']:x for x in call('/client-scopes')}
for scope in realm['clientScopes']:
 old=existing.get(scope['name'])
 if old:call('/client-scopes/'+old['id'],'PUT',{**scope,'id':old['id']})
 else:call('/client-scopes','POST',scope)
scopes={x['name']:x['id'] for x in call('/client-scopes')}
def mappers(path,desired):
 old={x['name']:x for x in call(path+'/protocol-mappers/models')}
 for name,m in old.items():
  if name not in {x['name'] for x in desired}:call(path+'/protocol-mappers/models/'+m['id'],'DELETE')
 for m in desired:
  if m['name'] in old:
   mid=old[m['name']]['id'];call(path+'/protocol-mappers/models/'+mid,'PUT',{**m,'id':mid})
  else:call(path+'/protocol-mappers/models','POST',m)
for scope in realm['clientScopes']:mappers('/client-scopes/'+scopes[scope['name']],scope.get('protocolMappers',[]))
roles={r['name']:r for r in call('/roles')}
if 'offline_access' not in roles:call('/roles','POST',{'name':'offline_access'})
offline=call('/roles/offline_access')
call('/client-scopes/'+scopes['offline_access']+'/scope-mappings/realm','POST',[offline])
# The original validation account can be retired. A later account using
# the same name must never inherit its offline access.
developer_id='00000000-0000-4000-8000-000000000002'
developers=call('/users?username=developer&exact=true')
if any(u.get('id')==developer_id and u.get('username')=='developer' and u.get('enabled') is True for u in developers):
 call(f'/users/{developer_id}/role-mappings/realm','POST',[offline])
for client in realm['clients']:
 old=existing_clients.get(client['clientId'])
 if old:call('/clients/'+old['id'],'PUT',{**client,'id':old['id']})
 else:call('/clients','POST',client)
existing={x['clientId']:x for x in call('/clients')}
for client in realm['clients']:
 mappers('/clients/'+existing[client['clientId']]['id'],client.get('protocolMappers',[]))
 for kind,key in [('default','defaultClientScopes'),('optional','optionalClientScopes')]:
  for name in client[key]:call(f"/clients/{existing[client['clientId']]['id']}/{kind}-client-scopes/{scopes[name]}",'PUT')
for path,mapper in audience_updates:
 call(path,'PUT',mapper)
 if call(path)['config'].get('included.custom.audience') != mapper['config']['included.custom.audience']:
  raise SystemExit('Business audience change was not confirmed')
# Account links: the service client may manage this realm's users and nothing
# else (no realm settings, clients or other realms).
accounts=existing.get('miy-accounts')
if accounts:
 service=call(f"/clients/{accounts['id']}/service-account-user")
 management=next(client for client in call('/clients?clientId=realm-management') if client['clientId']=='realm-management')
 role=call(f"/clients/{management['id']}/roles/manage-users")
 call(f"/users/{service['id']}/role-mappings/clients/{management['id']}",'POST',[role])
 # Core holds display names; an invited account carries only its sign-in name and
 # e-mail. A required first or last name would stop that person's first sign-in
 # on a profile form, so neither is required here.
 profile=call('/users/profile')
 required=[attribute for attribute in profile.get('attributes',[]) if attribute.get('name') in ('firstName','lastName') and 'required' in attribute]
 for attribute in required:del attribute['required']
 if required:call('/users/profile','PUT',profile)
print('Identity clients and scopes synchronized; existing realm and user subjects were preserved.')
