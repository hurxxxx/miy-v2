#!/usr/bin/env python3
"""Generate private server configuration; reuse credentials on every invocation."""
import argparse, ipaddress, json, os, re, secrets, shlex, sys, urllib.parse
from pathlib import Path
import site_brand
from server_addresses import canonical_origin, load_addresses, platform_web_root, validate_addresses


def port(value):
    value = int(value)
    if not 1 <= value <= 65535:
        raise argparse.ArgumentTypeError('Port must be between 1 and 65535')
    return value


def endpoint_bind(value):
    parsed = urllib.parse.urlsplit('//' + value)
    if (not parsed.hostname or parsed.port is None or parsed.path or parsed.query
            or parsed.fragment or parsed.username is not None or parsed.password is not None):
        raise ValueError('Use a numeric HOST:PORT for each internal bind')
    address = ipaddress.ip_address(parsed.hostname)
    if not address.is_loopback:
        raise ValueError('Internal Core binds must use loopback; public access goes through the fixed-purpose proxies')
    port(parsed.port)
    host = '[' + address.compressed + ']' if address.version == 6 else str(address)
    return f'{host}:{parsed.port}'


def sibling_origin(origin, profile, http_port, https_port, offset=1):
    """A separate origin on the same host: console (offset 1), dev portal (offset 2)."""
    parsed = urllib.parse.urlsplit(origin)
    host = '[' + parsed.hostname + ']' if ':' in parsed.hostname else parsed.hostname
    if profile == 'local':
        number = https_port if parsed.scheme == 'https' else http_port
    else:
        current = parsed.port or (443 if parsed.scheme == 'https' else 80)
        number = 9442 + offset if parsed.scheme == 'https' and current in (443, 8443) else current + offset
    port(number)
    return f'{parsed.scheme}://{host}:{number}'


def private_write(path, value):
    path.write_text(value, encoding='utf-8')
    path.chmod(0o600)


def env_text(values):
    return ''.join(f'{name}={shlex.quote(str(value))}\n' for name, value in values.items())

ROOT = Path(__file__).resolve().parent.parent
initial = argparse.ArgumentParser(add_help=False, allow_abbrev=False)
initial.add_argument('--addresses-file', type=Path)
initial.add_argument('--state-dir', type=Path, default=Path(os.getenv('MIY_STATE_DIR', str(ROOT / '.local'))))
state_options, _ = initial.parse_known_args()
previous_file = state_options.state_dir.resolve() / 'server.json'
previous = json.loads(previous_file.read_text()) if previous_file.exists() else {}
try:
    addresses = load_addresses(state_options.addresses_file) if state_options.addresses_file else {}
except (OSError, ValueError) as error:
    initial.error(str(error))
parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
parser.add_argument('--addresses-file', type=Path, help='Complete public address JSON; overrides environment defaults')
parser.add_argument('--check', action='store_true', help='Validate and print public addresses without writing state')
parser.add_argument('--output-dir', type=Path, help='Write a candidate elsewhere, retaining paths under --state-dir')
parser.add_argument('--web-root', default=os.getenv('MIY_WEB_ROOT', previous.get('webRoot')),
                    help='Absolute platform UI directory served by the three browser origins')
parser.add_argument('--profile', choices=['local', 'server'], default=os.getenv('MIY_SERVER_PROFILE', previous.get('profile', 'local')))
parser.add_argument('--origin', default=addresses.get('origin', os.getenv('MIY_ORIGIN', previous.get('origin'))))
parser.add_argument('--console-origin', default=addresses.get('consoleOrigin', os.getenv('MIY_CONSOLE_ORIGIN')),
                    help='Trusted console and identity origin; defaults to a separate port on the portal host')
parser.add_argument('--dev-portal-origin', default=addresses.get('devPortalOrigin', os.getenv('MIY_DEV_PORTAL_ORIGIN')),
                    help='Dev app portal origin (dev apps never share the prod portal origin); defaults to another port on the portal host')
parser.add_argument('--allow-http', action=argparse.BooleanOptionalAction, default=addresses.get('allowHttp', os.getenv('MIY_ALLOW_HTTP', '1' if previous.get('allowHttp') else '0') == '1'))
shared_login_env = os.getenv('MIY_SHARED_DEVELOPMENT_LOGIN')
parser.add_argument('--shared-development-login', action=argparse.BooleanOptionalAction,
                    default=None if shared_login_env is None else shared_login_env == '1',
                    help='Enable shared development account buttons for the configured origin; defaults to disabled')
parser.add_argument('--state-dir', type=Path, default=Path(os.getenv('MIY_STATE_DIR', str(ROOT / '.local'))))
parser.add_argument('--bind', default=os.getenv('MIY_BIND_ADDR', previous.get('bind', '127.0.0.1:18080')))
parser.add_argument('--console-bind', default=os.getenv('MIY_CONSOLE_BIND_ADDR', previous.get('consoleBind', '127.0.0.1:18081')))
parser.add_argument('--dev-portal-bind', default=os.getenv('MIY_DEV_PORTAL_BIND_ADDR', previous.get('devPortalBind', '127.0.0.1:18082')))
parser.add_argument('--postgres-port', type=port, default=port(os.getenv('MIY_POSTGRES_PORT', previous.get('postgresPort', 15432))))
parser.add_argument('--identity-port', type=port, default=port(os.getenv('MIY_IDENTITY_PORT', previous.get('identityPort', 18181))))
parser.add_argument('--http-port', type=port, default=port(os.getenv('MIY_HTTP_PORT', previous.get('httpPort', 18000))))
parser.add_argument('--https-port', type=port, default=port(os.getenv('MIY_HTTPS_PORT', previous.get('httpsPort', 18443))))
parser.add_argument('--console-http-port', type=port, default=port(os.getenv('MIY_CONSOLE_HTTP_PORT', previous.get('consoleHttpPort', 18001))))
parser.add_argument('--console-https-port', type=port, default=port(os.getenv('MIY_CONSOLE_HTTPS_PORT', previous.get('consoleHttpsPort', 18444))))
parser.add_argument('--dev-portal-http-port', type=port, default=port(os.getenv('MIY_DEV_PORTAL_HTTP_PORT', previous.get('devPortalHttpPort', 18002))))
parser.add_argument('--dev-portal-https-port', type=port, default=port(os.getenv('MIY_DEV_PORTAL_HTTPS_PORT', previous.get('devPortalHttpsPort', 18445))))
parser.add_argument('--proxy-bind', default=os.getenv('MIY_PROXY_BIND', previous.get('proxyBind', '127.0.0.1')))
parser.add_argument('--app-frame-origin', default=addresses.get('appFrameOrigin', os.getenv('MIY_APP_FRAME_ORIGIN')),
                    help='Business app frame origins: one {key} host label (domain) or {port} (port pool); '
                         'defaults to ports on the portal host')
parser.add_argument('--app-frame-ports', default=addresses.get('appFramePorts') if addresses else os.getenv('MIY_APP_FRAME_PORTS'),
                    help='Frame port pool first-last for a {port} template')
parser.add_argument('--app-frame-bind', default=os.getenv('MIY_APP_FRAME_BIND_ADDR', previous.get('appFrameBind', '127.0.0.1:18083')))
parser.add_argument('--ca-file', type=Path, default=os.getenv('MIY_CA_FILE') or None)
args = parser.parse_args()
if shared_login_env not in (None, '0', '1'):
    parser.error('MIY_SHARED_DEVELOPMENT_LOGIN must be 1 or 0')
if args.profile == 'server' and not args.origin:
    parser.error('--profile server requires --origin URL or MIY_ORIGIN; no server address is assumed')
try:
    origin = canonical_origin(args.origin or f'https://localhost:{args.https_port}', args.allow_http)
    stored_console = previous.get('consoleOrigin') if origin == previous.get('origin') else None
    console_origin = canonical_origin(args.console_origin or stored_console or sibling_origin(
        origin, args.profile, args.console_http_port, args.console_https_port), args.allow_http)
    stored_dev_portal = previous.get('devPortalOrigin') if origin == previous.get('origin') else None
    dev_portal_origin = canonical_origin(args.dev_portal_origin or stored_dev_portal or sibling_origin(
        origin, args.profile, args.dev_portal_http_port, args.dev_portal_https_port, offset=2), args.allow_http)
    origins = [origin, console_origin, dev_portal_origin]
    if len(set(origins)) != 3 or len({urllib.parse.urlsplit(value).scheme for value in origins}) != 1:
        raise ValueError('Portal, console and dev portal must be distinct origins using the same HTTP/HTTPS transport')
    args.bind = endpoint_bind(args.bind)
    args.console_bind = endpoint_bind(args.console_bind)
    args.dev_portal_bind = endpoint_bind(args.dev_portal_bind)
    args.app_frame_bind = endpoint_bind(args.app_frame_bind)
    if len({args.bind, args.console_bind, args.dev_portal_bind, args.app_frame_bind}) != 4:
        raise ValueError('Portal, console, dev portal and app frame internal binds must be distinct')
    # Business app frames: one origin per installation (docs/APP-FRAMES.md). Without
    # a domain template, frames take ports from a pool on the portal host (P3).
    portal_parts = urllib.parse.urlsplit(origin)
    # Stored frame settings belong to the stored portal origin, like the console.
    if not args.app_frame_origin and origin == previous.get('origin'):
        args.app_frame_origin = previous.get('appFrameOrigin')
        args.app_frame_ports = args.app_frame_ports or previous.get('appFramePorts')
    if not args.app_frame_origin:
        frame_host = '[' + portal_parts.hostname + ']' if ':' in portal_parts.hostname else portal_parts.hostname
        args.app_frame_origin = f'{portal_parts.scheme}://{frame_host}:{{port}}'
        args.app_frame_ports = args.app_frame_ports or ('18320-18339' if args.profile == 'local' else '20000-20199')
    frame_template = args.app_frame_origin
    frame = validate_addresses({'origin': origin, 'consoleOrigin': console_origin,
        'devPortalOrigin': dev_portal_origin, 'allowHttp': args.allow_http,
        'appFrameOrigin': frame_template, 'appFramePorts': args.app_frame_ports})
    frame_ports = frame['pool']
    frame_wildcard = frame['sources']
    bind = urllib.parse.urlsplit('//' + args.bind)
    console_bind = urllib.parse.urlsplit('//' + args.console_bind)
    ipaddress.ip_address(args.proxy_bind)
except (ValueError, argparse.ArgumentTypeError) as error:
    parser.error(str(error))
try:
    branding = site_brand.installation(previous)
    web_root = platform_web_root(
        args.web_root if args.web_root is not None else str(ROOT / 'web/platform/dist'),
        args.state_dir, args.output_dir)
except (OSError, ValueError) as error:
    parser.error(str(error))
# Installed apps call the portal from inside their own network namespace.
# Do not change the origin or send a probe while rendering or checking settings.
try:
    is_local = portal_parts.hostname == 'localhost' or ipaddress.ip_address(portal_parts.hostname).is_loopback
except ValueError:
    is_local = False
if is_local or portal_parts.hostname.endswith('.localhost'):
    print('Warning: the portal uses a loopback address. Inside an app container this points '
          'back to the app. Directory, file and other platform calls need a portal address '
          'reachable from both the browser and the container. See docs/SETUP.md.', file=sys.stderr)
if args.check:
    print(json.dumps({'origin': origin, 'consoleOrigin': console_origin, 'devPortalOrigin': dev_portal_origin,
        'appFrameOrigin': frame_template, 'appFramePorts': args.app_frame_ports, 'allowHttp': args.allow_http,
        'issuer': console_origin + '/identity/realms/miy', 'mcp': origin + '/mcp',
        'businessApi': origin + '/api/v1/business', 'businessMcp': origin + '/mcp/business',
        'cliInstall': origin + '/cli/install'}, indent=2))
    sys.exit(0)
LOCAL = args.state_dir.resolve()
OUTPUT = args.output_dir.absolute() if args.output_dir else LOCAL
if args.output_dir and (OUTPUT.exists() or OUTPUT.is_symlink()):
    parser.error('--output-dir must be a new directory')
OUTPUT.mkdir(mode=0o700, parents=True, exist_ok=True)
OUTPUT.chmod(0o700)
os.umask(0o077)
secret_file = LOCAL / 'credentials.json'
if secret_file.exists():
    credential_text = secret_file.read_text()
    s = json.loads(credential_text)
    if args.output_dir and not {'accounts_client', 'business_mcp', 'business_api'} <= s.keys():
        print('This candidate adds private client keys that are missing from the installed state. '
              'For an address change, upgrade the existing installation at its original origins '
              'and regenerate the candidate before switching addresses.', file=sys.stderr)
    # Installations from before account links have no service client secret.
    # Add it once; every existing value is kept.
    if 'accounts_client' not in s:
        s['accounts_client'] = secrets.token_hex(24)
        credential_text = json.dumps(s, indent=2)
else:
    s = {k: secrets.token_hex(24) for k in ['pg_admin', 'core', 'identity', 'identity_admin', 'web_client', 'resource_client', 'accounts_client', 'admin', 'developer', 'alice', 'bob']}
    s['encryption_key'] = secrets.token_hex(32)
    credential_text = json.dumps(s, indent=2)
for key in ["business_mcp", "business_api"]:
    if key not in s:
        s[key] = secrets.token_hex(32)
        credential_text = json.dumps(s, indent=2)
private_write(OUTPUT / 'credentials.json', credential_text)


def existing_env(name):
    # Preserve installation-specific settings such as the actual DB container and
    # runtime network. Managed values below replace their previous values.
    path = LOCAL / name
    result = {}
    if path.exists():
        for line in path.read_text().splitlines():
            if not line.strip() or line.lstrip().startswith('#'):
                continue
            key, separator, value = line.partition('=')
            if not separator or not re.fullmatch(r'[A-Z][A-Z0-9_]*', key):
                raise ValueError('Invalid environment setting in ' + name)
            result[key] = ' '.join(shlex.split(value))
    return result

parsed = urllib.parse.urlsplit(origin)
local_tls = args.profile == 'local' and parsed.scheme == 'https'
previous_ca = previous.get('caFile') if origin == previous.get('origin') and parsed.scheme == 'https' else None
ca_file = args.ca_file.resolve() if args.ca_file else (Path(previous_ca) if previous_ca else (LOCAL / 'caddy/caddy/pki/authorities/local/root.crt' if local_tls else None))
# Retain explicit opt-in only for the same configured origin. Moving a server
# to another address requires a fresh opt-in rather than exposing accounts there.
shared_development_login = (args.shared_development_login if args.shared_development_login is not None
                            else previous.get('sharedDevelopmentLogin') is True and origin == previous.get('origin'))
# Each browser flow uses its configured origin. Explicit loopback HTTP profiles
# remain supported; the HTTPS profile no longer issues sessions through an alias.
development_origin = origin
development_login = shared_development_login or (args.profile == 'local' and is_local)
config = {
    'profile': args.profile, 'origin': origin, 'consoleOrigin': console_origin, 'devPortalOrigin': dev_portal_origin,
    'allowHttp': args.allow_http,
    'bind': args.bind, 'consoleBind': args.console_bind, 'devPortalBind': args.dev_portal_bind,
    'postgresPort': args.postgres_port, 'identityPort': args.identity_port,
    'httpPort': args.http_port, 'httpsPort': args.https_port, 'proxyBind': args.proxy_bind,
    'consoleHttpPort': args.console_http_port, 'consoleHttpsPort': args.console_https_port,
    'devPortalHttpPort': args.dev_portal_http_port, 'devPortalHttpsPort': args.dev_portal_https_port,
    'appFrameOrigin': frame_template, 'appFramePorts': args.app_frame_ports, 'appFrameBind': args.app_frame_bind,
    'identityAdminUrl': f'http://127.0.0.1:{args.identity_port}/identity',
    'developmentOrigin': development_origin, 'developmentLogin': development_login,
    'sharedDevelopmentLogin': shared_development_login,
    'caFile': str(ca_file) if ca_file else None,
    'proxyMode': 'local' if args.profile == 'local' else 'external',
    'cliReleaseDir': os.getenv('MIY_CLI_RELEASE_DIR', previous.get('cliReleaseDir', str(LOCAL / 'cli-downloads'))),
    'cliInstallerDir': os.getenv('MIY_CLI_INSTALLER_DIR', previous.get('cliInstallerDir', str(LOCAL / 'cli-installers'))),
}
config.update(branding)
if args.web_root is not None:
    config['webRoot'] = str(web_root)
private_write(OUTPUT / 'server.json', json.dumps(config, indent=2) + '\n')
private_write(OUTPUT / 'compose.env', env_text({**existing_env('compose.env'),
    'MIY_PG_ADMIN_PASSWORD': s['pg_admin'], 'MIY_IDENTITY_PASSWORD': s['identity'],
    'MIY_IDENTITY_ADMIN_PASSWORD': s['identity_admin'],
    'MIY_ORIGIN': origin, 'MIY_CONSOLE_ORIGIN': console_origin, 'MIY_DEV_PORTAL_ORIGIN': dev_portal_origin,
    'MIY_STATE_DIR': LOCAL, 'MIY_POSTGRES_PORT': args.postgres_port,
    'MIY_IDENTITY_PORT': args.identity_port, 'MIY_HTTP_PORT': args.http_port,
    'MIY_HTTPS_PORT': args.https_port, 'MIY_PROXY_BIND': args.proxy_bind,
    'MIY_CONSOLE_HTTP_PORT': args.console_http_port, 'MIY_CONSOLE_HTTPS_PORT': args.console_https_port,
    'MIY_DEV_PORTAL_HTTP_PORT': args.dev_portal_http_port, 'MIY_DEV_PORTAL_HTTPS_PORT': args.dev_portal_https_port,
    'MIY_CORE_UPSTREAM': args.bind, 'MIY_CONSOLE_CORE_UPSTREAM': args.console_bind,
    'MIY_DEV_PORTAL_CORE_UPSTREAM': args.dev_portal_bind,
    'MIY_PORTAL_HOST': urllib.parse.urlsplit(origin).netloc,
    'MIY_CONSOLE_HOST': urllib.parse.urlsplit(console_origin).netloc,
    'MIY_DEV_PORTAL_HOST': urllib.parse.urlsplit(dev_portal_origin).netloc,
    'MIY_PORTAL_PORT': parsed.port or (443 if parsed.scheme == 'https' else 80),
    'MIY_CONSOLE_PORT': urllib.parse.urlsplit(console_origin).port or (443 if parsed.scheme == 'https' else 80),
    'MIY_DEV_PORTAL_PORT': urllib.parse.urlsplit(dev_portal_origin).port or (443 if parsed.scheme == 'https' else 80),
    'MIY_PUBLIC_SCHEME': parsed.scheme,
    # Caddy site addresses for every frame origin of the pool (or the host pattern),
    # and the portal frame-src that names exactly those origins.
    'MIY_APP_FRAME_SITES': ', '.join(frame_template.replace('{port}', str(value)) for value in frame_ports)
        if frame_ports else frame_wildcard,
    # CSP cannot list a whole pool compactly: frame-src takes the port wildcard of
    # the frame host (platform ports there keep frame-ancestors 'none').
    'MIY_APP_FRAME_SOURCES': frame_template.replace('{port}', '*') if frame_ports else frame_wildcard,
    'MIY_APP_FRAME_CORE_UPSTREAM': args.app_frame_bind,
    'MIY_IDENTITY_UPSTREAM': f'127.0.0.1:{args.identity_port}',
    # Compose gives inherited environment variables precedence over its env
    # file. Do not let the original MIY_WEB_ROOT override a later --web-root.
    'MIY_PLATFORM_WEB_DIR': web_root,
    'MIY_SITE_BRAND_PUBLIC_DIR': (Path(branding['siteBrandFile']).parent
                                  if branding.get('siteBrandDir') else ROOT / 'branding/default'),
    'MIY_CADDY_CONFIG': ROOT / 'ops' / ('Caddyfile' if local_tls else 'Caddyfile.http'),
}))
runtime = {**{key: value for key, value in existing_env('runtime.env').items()
                    if key not in ('MIY_CA_FILE', 'MIY_APP_FRAME_PORTS')},
    'DATABASE_URL': f"postgres://miy_core:{s['core']}@127.0.0.1:{args.postgres_port}/miy_core",
    'PROVISION_DATABASE_URL': f"postgres://postgres:{s['pg_admin']}@127.0.0.1:{args.postgres_port}/postgres",
    'MIY_ORIGIN': origin, 'MIY_CONSOLE_ORIGIN': console_origin, 'MIY_DEV_PORTAL_ORIGIN': dev_portal_origin,
    'MIY_ISSUER': console_origin + '/identity/realms/miy',
    'MIY_ALLOW_HTTP': '1' if args.allow_http else '0', 'MIY_BIND_ADDR': args.bind,
    'MIY_CONSOLE_BIND_ADDR': args.console_bind, 'MIY_DEV_PORTAL_BIND_ADDR': args.dev_portal_bind,
    'MIY_APP_FRAME_ORIGIN': frame_template, 'MIY_APP_FRAME_BIND_ADDR': args.app_frame_bind,
    'MIY_FRAME_RUNTIME_DIR': LOCAL / 'frame-runtime',
    'MIY_DEV_LOGIN': 'shared' if shared_development_login else '1' if development_login else '0',
    'MIY_DEV_ORIGIN': development_origin,
    'MIY_BUSINESS_MCP_SECRET': s['business_mcp'], 'MIY_BUSINESS_API_SECRET': s['business_api'],
    'MIY_WEB_SECRET': s['web_client'], 'MIY_RESOURCE_SECRET': s['resource_client'],
    # Account links: Core creates sign-in accounts and sets passwords through the
    # loopback identity address with a client limited to this realm's users.
    'MIY_IDENTITY_ADMIN_URL': config['identityAdminUrl'], 'MIY_ACCOUNTS_SECRET': s['accounts_client'],
    'MIY_ENCRYPTION_KEY': s['encryption_key'], 'MIY_ARTIFACTS': LOCAL / 'artifacts',
    'MIY_CLI_RELEASE_DIR': config['cliReleaseDir'],
    'MIY_CLI_INSTALLER_DIR': config['cliInstallerDir'],
}
if frame_ports:
    runtime['MIY_APP_FRAME_PORTS'] = args.app_frame_ports
if ca_file:
    runtime['MIY_CA_FILE'] = ca_file
private_write(OUTPUT / 'runtime.env', env_text(runtime))
(OUTPUT / 'init.sql').write_text(f"""
REVOKE CONNECT, TEMPORARY ON DATABASE postgres FROM PUBLIC;
REVOKE CONNECT, TEMPORARY ON DATABASE template1 FROM PUBLIC;
CREATE ROLE miy_core LOGIN PASSWORD '{s['core']}' NOSUPERUSER NOCREATEDB NOCREATEROLE;
CREATE ROLE miy_identity LOGIN PASSWORD '{s['identity']}' NOSUPERUSER NOCREATEDB NOCREATEROLE;
CREATE DATABASE miy_core OWNER miy_core;
CREATE DATABASE miy_identity OWNER miy_identity;
REVOKE ALL ON DATABASE miy_core FROM PUBLIC;
REVOKE ALL ON DATABASE miy_identity FROM PUBLIC;
GRANT CONNECT ON DATABASE miy_core TO miy_core;
GRANT CONNECT ON DATABASE miy_identity TO miy_identity;
""")
audience = {'name':'audience','protocol':'openid-connect','protocolMapper':'oidc-audience-mapper','config':{'included.custom.audience':origin+'/mcp','access.token.claim':'true','id.token.claim':'false'}}
subject = {'name':'subject','protocol':'openid-connect','protocolMapper':'oidc-sub-mapper','config':{'access.token.claim':'true','introspection.token.claim':'true'}}
auth_time={'name':'auth_time','protocol':'openid-connect','protocolMapper':'oidc-usersessionmodel-note-mapper',
           'config':{'user.session.note':'AUTH_TIME','claim.name':'auth_time','jsonType.label':'long',
                     'id.token.claim':'true','access.token.claim':'true','introspection.token.claim':'true'}}
clients = [
    {'clientId':'miy-web','secret':s['web_client'],'publicClient':False,'standardFlowEnabled':True,'redirectUris':[value+'/auth/callback' for value in [origin,console_origin,dev_portal_origin]],'webOrigins':[origin,console_origin],'attributes':{'pkce.code.challenge.method':'S256','post.logout.redirect.uris':'##'.join(value+'/' for value in [origin,console_origin,dev_portal_origin]),'backchannel.logout.url':console_origin+'/auth/backchannel','backchannel.logout.session.required':'true'},'protocolMappers':[auth_time,{'name':'web-audience','protocol':'openid-connect','protocolMapper':'oidc-audience-mapper','config':{'included.custom.audience':'miy-web','access.token.claim':'true','id.token.claim':'false'}}]},
    {'clientId':'miy-codex','publicClient':True,'standardFlowEnabled':True,'directAccessGrantsEnabled':False,'redirectUris':['http://127.0.0.1:18555/callback'],'attributes':{'pkce.code.challenge.method':'S256'},'protocolMappers':[audience]},
    {'clientId':origin+'/mcp','secret':s['resource_client'],'publicClient':False,'standardFlowEnabled':False,'serviceAccountsEnabled':False,'attributes':{'resource_url':origin+'/mcp'}},
]
for c in clients:
    c.update({'enabled':True,'protocol':'openid-connect','fullScopeAllowed':False,'defaultClientScopes':['miy.read'],'optionalClientScopes':['miy.dev','offline_access']})
from business_identity import SCOPES as BUSINESS_SCOPES, resource_clients
clients.extend(resource_clients(origin,s))
# Service client for account links. It carries no miy.* scope, so its tokens are
# not platform API credentials; configure-identity.py gives its service account
# the realm's manage-users role (full scope: that role must reach the token).
clients.append({'clientId':'miy-accounts','secret':s['accounts_client'],'enabled':True,'protocol':'openid-connect','publicClient':False,
    'standardFlowEnabled':False,'implicitFlowEnabled':False,'directAccessGrantsEnabled':False,'serviceAccountsEnabled':True,
    'fullScopeAllowed':True,'defaultClientScopes':[],'optionalClientScopes':[]})
# Sign-in protections every new realm starts with. configure-identity.py fills in
# the same values where an existing realm has none and keeps an operator's own.
protections = {'bruteForceProtected':True,'permanentLockout':False,'failureFactor':10,'waitIncrementSeconds':60,
    'maxFailureWaitSeconds':900,'maxDeltaTimeSeconds':43200,'quickLoginCheckMilliSeconds':1000,'minimumQuickLoginWaitSeconds':60,
    'passwordPolicy':'length(8) and notUsername(undefined)',
    'internationalizationEnabled':True,'supportedLocales':['ko','en'],'defaultLocale':'ko'}
realm = {'realm':'miy','enabled':True,'attributes':{'frontendUrl':console_origin+'/identity'},'sslRequired':'none' if parsed.scheme == 'http' else 'external','registrationAllowed':False,'accessTokenLifespan':45,'ssoSessionIdleTimeout':1800,'revokeRefreshToken':True,'refreshTokenMaxReuse':0,
 **protections,
 'clients':clients,'clientScopes':[{'name':n,'protocol':'openid-connect','attributes':{'include.in.token.scope':'true'},'protocolMappers':[subject]} for n in ['miy.read','miy.dev','offline_access',*BUSINESS_SCOPES]],
 'roles':{'realm':[{'name':'offline_access','description':'Allow explicit developer OAuth refresh grants'}]},
 'users':[{'id':f'00000000-0000-4000-8000-{i:012d}','username':n,'enabled':True,'emailVerified':True,'firstName':n,'lastName':'Validation','email':n+'@miy.invalid','realmRoles':['offline_access'] if n=='developer' else [],'credentials':[{'type':'password','value':s[n],'temporary':False}]} for i,n in enumerate(['admin','developer','alice','bob'],1)]}
if branding:
    realm['loginTheme'] = 'miy'
(OUTPUT / 'realm.json').write_text(json.dumps(realm,indent=2))
(OUTPUT / 'credentials.json').chmod(0o600)
# These individual files are read-only container mounts under other UIDs. Their
# host directory remains 0700; other host users cannot traverse to these files.
for filename in ['init.sql','realm.json']:
    (OUTPUT / filename).chmod(0o644)
if not args.output_dir:
    (LOCAL/'artifacts').mkdir(exist_ok=True)
print('Private server configuration ready. Existing credentials were preserved.')
# Port separation is supported. Explain host-only cookie separation without
# implying that sibling hostnames prevent parent-domain cookie flooding.
hosts = {urllib.parse.urlsplit(value).hostname for value in [origin, console_origin, dev_portal_origin]}
if len(hosts) < 3:
    print('Deployment profile: port separation (supported). Origins on one host share cookies: '
          'app code can plant another origin\'s session/login cookie or flood cookies. Separate '
          'hostnames separate host-only cookies; no port-mode workaround is applied.', file=sys.stderr)
else:
    print('Deployment profile: separate hostnames (recommended). Host-only cookies are separated.')
print('Hostnames under the same registrable domain can still receive parent-domain cookies, '
      'so cookie flooding remains possible.', file=sys.stderr)
