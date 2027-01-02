using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Security.AccessControl;
using System.Security.Cryptography;
using System.Security.Principal;
using System.Text;
using System.Threading.Tasks;
using System.Web.Script.Serialization;
using System.Windows.Forms;

namespace Miy.Setup
{
    internal static class Json
    {
        internal static readonly JavaScriptSerializer Serializer = new JavaScriptSerializer { MaxJsonLength = 1048576 };
        internal static Dictionary<string, object> Parse(string text) { return Serializer.Deserialize<Dictionary<string, object>>(text); }
        internal static string Text(Dictionary<string, object> value, string key)
        {
            object found;
            return value != null && value.TryGetValue(key, out found) && found != null ? Convert.ToString(found) : "";
        }
        internal static bool Flag(Dictionary<string, object> value, string key)
        {
            object found;
            return value != null && value.TryGetValue(key, out found) && found is bool && (bool)found;
        }
        internal static Dictionary<string, object> Object(Dictionary<string, object> value, string key)
        {
            object found;
            return value != null && value.TryGetValue(key, out found) ? found as Dictionary<string, object> : null;
        }
        internal static void Write(string path, object value) { File.WriteAllText(path, Serializer.Serialize(value), new UTF8Encoding(false)); }
    }

    // A failure whose message is already written for the person in front of the window.
    internal sealed class SetupError : Exception { internal SetupError(string message) : base(message) { } }

    // The scripts report English text for terminals, so the window explains each failure here:
    // the Korean text first, then the beginning of every script message it stands for. {0} is the
    // code in the message's parentheses. scripts/test-windows-installer-package.py finds gaps.
    internal static class Guidance
    {
        internal const string Damaged = "설치 파일이 손상되었습니다. 이미 설치된 파일은 바꾸지 않았습니다.\r\n설치 파일을 새로 내려받아 다시 실행하세요.";
        internal const string Windows = "이 설치 프로그램은 64비트(x64) Windows에서만 실행할 수 있습니다.\r\n다른 PC를 쓰거나 관리자에게 문의하세요.";
        internal const string Helper = "설치 상태를 읽지 못했습니다. 기존 서버 설정은 그대로 있습니다.\r\n이 창을 닫고 설치 파일을 다시 실행하세요. 계속 실패하면 보안 프로그램이 PowerShell을 막는지 관리자에게 확인하세요.";
        // The label above the address on the portal's installation page (cliInstall.guiServerCommand).
        internal const string AddressSource = "MIY 포털 설치 페이지의 ‘설치에 입력할 서버 주소’";
        private static readonly string[][] Entries = {
            new[] { "서버 주소를 입력하세요.\r\n" + AddressSource + "를 복사해 넣으세요. 찾을 수 없으면 관리자에게 물어보세요.",
                "Enter your company server URL." },
            new[] { "서버 주소 형식이 올바르지 않습니다.\r\nhttp:// 또는 https://로 시작하는 주소만 입력하세요. 포트는 붙여도 되지만 그 뒤의 경로는 빼야 합니다.",
                "Use a complete http:// or https:// server address" },
            new[] { "이 주소는 다른 주소로 이동합니다. 바뀐 설정은 없습니다.\r\n" + AddressSource + "를 그대로 복사해 넣으세요. http://를 https://로 바꿔야 할 수도 있습니다.",
                "The server did not return its capabilities directly." },
            new[] { "연결은 됐지만 MIY 서버가 아닌 주소입니다. 바뀐 설정은 없습니다.\r\n회사 홈페이지나 제품 소개 페이지가 아니라 MIY 포털의 주소가 필요합니다.\r\n" + AddressSource + "를 복사해 넣으세요. 찾을 수 없으면 관리자에게 물어보세요.",
                "The address answered, but it is not a MIY server." },
            new[] { "MIY 서버이지만 이 설치 파일과 버전이 맞지 않습니다. 바뀐 설정은 없습니다.\r\n연결할 서버의 포털 설치 페이지에서 설치 파일을 새로 내려받아 실행하세요. 계속 실패하면 관리자에게 알려 주세요.",
                "This address does not expose a compatible MIY server" },
            new[] { "서버가 요청을 처리하지 못했습니다. ({0}) 바뀐 설정은 없습니다.\r\n주소가 " + AddressSource + "와 같은지 확인하고 잠시 뒤 다시 시도하세요.\r\n계속 실패하면 괄호 안의 내용을 관리자에게 알려 주세요.",
                "The server answered with an error" },
            new[] { "서버의 인증서를 신뢰할 수 없어 연결하지 않았습니다. 바뀐 설정은 없습니다.\r\n주소가 " + AddressSource + "와 같은지, 이 PC의 날짜와 시간이 맞는지 확인하세요.\r\n둘 다 맞으면 관리자에게 이 PC에 회사 인증서를 등록해 달라고 요청하세요.",
                "This PC does not trust the server certificate." },
            new[] { "서버에 연결하지 못했습니다. 바뀐 설정은 없습니다.\r\n주소의 철자와 http·https 구분, 인터넷이나 사내망 연결을 확인하고 다시 시도하세요.\r\n계속 실패하면 관리자에게 서버가 켜져 있는지 확인하세요.",
                "Cannot connect to the server." },
            new[] { "이 PC에서 MIY CLI를 실행하지 못했습니다. (오류 코드 {0})\r\n기존 서버 설정은 그대로 있습니다. 설치 파일을 새로 내려받아 다시 실행하세요.\r\n계속 실패하면 오류 코드를 관리자에게 알려 주세요.",
                "Windows could not run the bundled CLI", "Windows could not run the staged CLI" },
            new[] { "MIY CLI가 제때 응답하지 않았습니다.\r\n터미널과 MIY를 쓰는 AI 도구를 모두 닫고 다시 시도하세요.",
                "The CLI configuration operation timed out." },
            new[] { "MIY CLI가 보낸 서버 설정 정보를 읽지 못했습니다. 기존 서버 설정은 그대로 있습니다.\r\n설치 파일을 새로 내려받아 다시 실행하세요. 계속 실패하면 이 화면을 관리자에게 보여 주세요.",
                "The CLI returned an oversized configuration response.", "The CLI configuration response could not be read.", "The CLI configuration response could not be verified." },
            new[] { "이 PC의 서버 설정을 처리하지 못했습니다. ({0})\r\n기존 서버 설정은 초기화하지 않았습니다. 다시 시도하고, 계속 실패하면 괄호 안의 내용을 관리자에게 알려 주세요.",
                "CLI configuration failed" },
            new[] { "이 PC에 등록된 서버가 너무 많아 표시하지 못했습니다.\r\n터미널에서 miy context list로 등록된 서버를 확인하세요.",
                "Too many server contexts to display." },
            new[] { "설치 폴더를 사용할 수 없습니다. 바뀐 파일은 없습니다.\r\n사용자 폴더가 네트워크 드라이브에 있거나 다른 폴더로 연결되어 있는지 관리자에게 확인하세요.",
                "Use the dedicated per-user MIY installation directory.", "Choose a dedicated installation directory", "Choose a per-user installation directory.", "Choose the existing installation directory.",
                "Use a local drive for the CLI installation.", "Installation paths must not traverse", "Run the installer from an extracted release outside" },
            new[] { "설치 폴더에 이 설치 프로그램이 만들지 않은 파일이 있어 멈췄습니다. 그 파일은 그대로 있습니다.\r\n%LOCALAPPDATA%\\Programs\\miy\\bin 폴더의 파일을 다른 곳으로 옮기고 다시 시도하세요.",
                "The MIY install directory contains unmanaged files.", "The installation directory contains unmanaged files.", "This directory is not owned by the miy installer.",
                "An unmanaged miy.exe exists", "The installer stage contains an unmanaged item" },
            new[] { "설치된 miy.exe가 설치 기록과 달라 멈췄습니다. 파일은 그대로 있습니다.\r\n%LOCALAPPDATA%\\Programs\\miy\\bin 폴더의 miy.exe와 .miy-install.json을 다른 곳으로 옮기고 다시 설치하세요.",
                "The installed binary differs from its ownership record." },
            new[] { "설치 폴더의 소유자나 권한이 지금 사용자와 맞지 않아 멈췄습니다.\r\n처음 설치한 Windows 계정으로 실행하거나, 관리자에게 설치 폴더의 권한을 확인해 달라고 하세요.",
                "Installation ownership does not match", "The install directory is owned by another user.", "The install directory permits another identity" },
            new[] { "다른 MIY 설치나 제거가 진행 중입니다. 그 작업이 끝난 뒤 다시 시도하세요.",
                "Another installer or uninstaller is using this installation." },
            new[] { "MIY CLI가 사용 중이라 파일을 바꾸지 못했습니다.\r\n터미널과 MIY를 쓰는 AI 도구를 모두 닫고 다시 시도하세요.",
                "The installed CLI or metadata is in use." },
            new[] { "작업을 끝내지 못했습니다. 복구에 필요한 파일은 보존했습니다.\r\n터미널과 MIY를 쓰는 AI 도구를 모두 닫고 이 설치 파일을 다시 실행하세요.",
                "Installation recovery is pending.", "Uninstall recovery is pending.", "The installer could not complete." },
            new[] { "이전 설치 기록을 확인하지 못해 멈췄습니다. 지금 있는 파일과 백업은 그대로 있습니다.\r\n설치 폴더를 지우지 말고 이 화면을 관리자에게 보여 주세요.",
                "The installation recovery", "A file changed outside the interrupted installation.", "The installation backup failed verification.", "Installation metadata is" },
            new[] { Damaged,
                "The embedded CLI archive or executable failed its integrity check.", "The release ZIP", "The release provenance", "The release is not a Windows", "The executable header is invalid.", "The staged executable failed its version check." },
            new[] { Windows, "Use 64-bit PowerShell on Windows x64." },
            new[] { "Windows PowerShell 5.1 이상이 필요합니다. Windows를 업데이트한 뒤 다시 실행하세요.",
                "PowerShell 5.1 or newer is required." },
            new[] { "이 창이 열려 있는 동안 서버 설정이 바뀌어 설치하지 않았습니다.\r\n이 창을 닫고 설치 파일을 다시 실행하세요.",
                "Server settings changed while this window was open." },
            new[] { "CLI는 설치했지만 그사이 서버 설정이 바뀌었습니다. 기존 서버 설정은 초기화하지 않았습니다.\r\n새 터미널에서 miy context list로 현재 서버를 확인하세요.",
                "The binary is installed, but server" },
            new[] { "CLI는 설치했지만 서버를 등록하지 못했습니다. 기존 서버 설정은 초기화하지 않았습니다.\r\nCLI 제거를 누른 뒤 다시 설치해 보세요. 계속 실패하면 이 화면을 관리자에게 보여 주세요.",
                "The CLI binary is installed, but" }
        };
        internal static string For(string message, string code)
        {
            foreach (string[] entry in Entries)
                for (int index = 1; index < entry.Length; index++)
                    if (message.StartsWith(entry[index], StringComparison.Ordinal))
                    {
                        int open = message.IndexOf('('), close = message.IndexOf(')', open + 1);
                        return entry[0].Replace("{0}", open >= 0 && close > open ? message.Substring(open + 1, close - open - 1) : code);
                    }
            return "설치 작업을 끝내지 못했습니다. (코드 " + code + ")\r\n이 창을 닫고 설치 파일을 다시 실행해 상태를 확인하세요. 계속 실패하면 코드를 관리자에게 알려 주세요.";
        }
        internal static string For(Exception error) { return error is SetupError ? error.Message : For("", "7"); }
    }

    internal sealed class Reply
    {
        internal int Code;
        internal Dictionary<string, object> Envelope;
        internal Dictionary<string, object> Data { get { return Json.Object(Envelope, "data"); } }
        internal string Error
        {
            get
            {
                Dictionary<string, object> error = Json.Object(Envelope, "error");
                return Guidance.For(Json.Text(error, "message"), Json.Text(error, "code"));
            }
        }
    }

    // All scripts and the native CLI are extracted into a fresh, private directory.
    // Never execute a helper downloaded from the server entered in the UI.
    internal sealed class Package : IDisposable
    {
        internal readonly string DirectoryPath;
        internal readonly Dictionary<string, object> Metadata;
        internal static string Hash(string path)
        {
            using (SHA256 sha = SHA256.Create())
            using (FileStream stream = File.OpenRead(path))
                return BitConverter.ToString(sha.ComputeHash(stream)).Replace("-", "").ToLowerInvariant();
        }
        private static void NoReparse(string path)
        {
            const string refusal = "임시 폴더를 사용할 수 없습니다.\r\nTEMP 폴더가 네트워크 드라이브에 있거나 다른 폴더로 연결되어 있는지 관리자에게 확인하세요.";
            string current = Path.GetFullPath(path);
            if (current.StartsWith(@"\\", StringComparison.Ordinal)) throw new SetupError(refusal);
            while (!String.IsNullOrEmpty(current))
            {
                if ((File.Exists(current) || Directory.Exists(current)) && (File.GetAttributes(current) & FileAttributes.ReparsePoint) != 0)
                    throw new SetupError(refusal);
                current = Path.GetDirectoryName(current);
            }
        }
        private void Resource(string name, string output)
        {
            using (Stream input = Assembly.GetExecutingAssembly().GetManifestResourceStream(name))
            {
                if (input == null) throw new SetupError(Guidance.Damaged);
                using (FileStream target = new FileStream(Path.Combine(DirectoryPath, output), FileMode.CreateNew, FileAccess.Write, FileShare.None)) input.CopyTo(target);
            }
        }
        internal Package()
        {
            if (Environment.OSVersion.Platform != PlatformID.Win32NT || !Environment.Is64BitProcess)
                throw new SetupError(Guidance.Windows);
            string root = Path.GetTempPath();
            NoReparse(root);
            DirectoryPath = Path.Combine(root, "MiySetup-" + Guid.NewGuid().ToString("N"));
            DirectorySecurity access = new DirectorySecurity();
            SecurityIdentifier user = WindowsIdentity.GetCurrent().User;
            access.SetOwner(user);
            access.SetAccessRuleProtection(true, false);
            access.AddAccessRule(new FileSystemAccessRule(user, FileSystemRights.FullControl,
                InheritanceFlags.ContainerInherit | InheritanceFlags.ObjectInherit, PropagationFlags.None, AccessControlType.Allow));
            Directory.CreateDirectory(DirectoryPath, access);
            try
            {
                Resource("Miy.Installer.json", "installer.json");
                Metadata = Json.Parse(File.ReadAllText(Path.Combine(DirectoryPath, "installer.json"), new UTF8Encoding(false, true)));
                Resource("Miy.Cli.zip", "cli.zip");
                if (Hash(Path.Combine(DirectoryPath, "cli.zip")) != Json.Text(Metadata, "archiveSha256"))
                    throw new SetupError(Guidance.Damaged);
                Resource("Miy.Bridge.ps1", "bridge.ps1");
                string[] expected = { "miy.exe", "release.json", "install-cli.ps1", "update-cli.ps1", "uninstall-cli.ps1", "windows-cli-common.ps1" };
                HashSet<string> names = new HashSet<string>(StringComparer.Ordinal);
                using (ZipArchive archive = ZipFile.OpenRead(Path.Combine(DirectoryPath, "cli.zip")))
                {
                    foreach (ZipArchiveEntry entry in archive.Entries)
                    {
                        if (Array.IndexOf(expected, entry.FullName) < 0 || !names.Add(entry.FullName) || entry.Length > 268435456)
                            throw new SetupError(Guidance.Damaged);
                        entry.ExtractToFile(Path.Combine(DirectoryPath, entry.FullName));
                    }
                }
                if (names.Count != expected.Length) throw new SetupError(Guidance.Damaged);
                if (Hash(Path.Combine(DirectoryPath, "miy.exe")) != Json.Text(Metadata, "cliBinarySha256"))
                    throw new SetupError(Guidance.Damaged);
                Dictionary<string, object> release = Json.Parse(File.ReadAllText(Path.Combine(DirectoryPath, "release.json")));
                if (Json.Text(release, "commit") != Json.Text(Metadata, "cliCommit") || Json.Text(release, "version") != Json.Text(Metadata, "version") ||
                    Json.Text(release, "target") != "x86_64-pc-windows-msvc" || Json.Text(release, "binarySha256") != Json.Text(Metadata, "cliBinarySha256"))
                    throw new SetupError(Guidance.Damaged);
            }
            catch { Dispose(); throw; }
        }
        internal Reply Run(Dictionary<string, object> request)
        {
            string requestPath = Path.Combine(DirectoryPath, "request-" + Guid.NewGuid().ToString("N") + ".json");
            Json.Write(requestPath, request);
            ProcessStartInfo start = new ProcessStartInfo();
            start.FileName = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.System), @"WindowsPowerShell\v1.0\powershell.exe");
            start.Arguments = "-NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File " + Quote(Path.Combine(DirectoryPath, "bridge.ps1")) + " -RequestPath " + Quote(requestPath);
            start.WorkingDirectory = DirectoryPath;
            start.UseShellExecute = false;
            start.CreateNoWindow = true;
            start.RedirectStandardOutput = true;
            start.RedirectStandardError = true;
            start.StandardOutputEncoding = Encoding.UTF8;
            start.StandardErrorEncoding = Encoding.UTF8;
            try
            {
                using (Process process = new Process { StartInfo = start })
                {
                    if (!process.Start()) throw new SetupError(Guidance.Helper);
                    Task<string> output = process.StandardOutput.ReadToEndAsync();
                    Task<string> error = process.StandardError.ReadToEndAsync();
                    // Do not kill a live installation transaction. Network and native
                    // config operations have their own bounded timeouts in the bridge.
                    process.WaitForExit();
                    string text = output.Result;
                    string ignored = error.Result; // Never expose raw native output or secrets.
                    Dictionary<string, object> envelope;
                    try { envelope = Json.Parse(text); }
                    catch { throw new SetupError(Guidance.Helper); }
                    if (Json.Flag(envelope, "ok") != (process.ExitCode == 0)) throw new SetupError(Guidance.Helper);
                    return new Reply { Code = process.ExitCode, Envelope = envelope };
                }
            }
            catch (System.ComponentModel.Win32Exception) { throw new SetupError(Guidance.Helper); }
            finally { File.Delete(requestPath); }
        }
        internal static string Quote(string value)
        {
            StringBuilder result = new StringBuilder("\"");
            int slashes = 0;
            foreach (char c in value)
            {
                if (c == '\\') { slashes++; continue; }
                if (c == '"') { result.Append('\\', slashes * 2 + 1); result.Append(c); }
                else { result.Append('\\', slashes); result.Append(c); }
                slashes = 0;
            }
            result.Append('\\', slashes * 2); result.Append('"');
            return result.ToString();
        }
        public void Dispose()
        {
            try { if (DirectoryPath != null && Directory.Exists(DirectoryPath)) Directory.Delete(DirectoryPath, true); }
            catch { /* A locked helper is left private; never delete outside this UUID directory. */ }
        }
    }

    // Windows enlarges text by the display scale, so every other size has to grow with it.
    // The native renderer supplies both values because CI desktops only have 100% scaling.
    internal sealed class Display
    {
        private readonly float scale;
        private readonly Rectangle? area;
        internal Display() { using (Graphics screen = Graphics.FromHwnd(IntPtr.Zero)) scale = screen.DpiX / 96F; }
        internal Display(int percent, Size area) { scale = percent / 100F; this.area = new Rectangle(Point.Empty, area); }
        internal int Px(float size) { return (int)Math.Ceiling(size * scale); }
        internal Font TextFont(float points, FontStyle style) { return new Font("Malgun Gothic", points * scale * 96F / 72F, style, GraphicsUnit.Pixel); }
        internal Rectangle Area(Form form) { return area ?? (form.IsHandleCreated ? Screen.FromControl(form) : Screen.PrimaryScreen).WorkingArea; }
    }

    internal sealed class SetupForm : Form
    {
        private readonly Package package;
        private readonly string installDirectory;
        private readonly Display display;
        private readonly Panel page = new Panel { Name = "Page", Dock = DockStyle.Fill };
        private readonly Label title = new Label { Name = "Title", Text = "회사 서버에 연결할 MIY CLI 설치" };
        private readonly Label version = new Label { Name = "Version" };
        private readonly Label existing = new Label { Name = "Existing", Text = "CLI 설치 상태와 서버 설정을 확인하고 있습니다…", ForeColor = Color.DimGray };
        private readonly Label addressLabel = new Label { Name = "AddressLabel", Text = "대상 서버 주소" };
        private readonly TextBox server = new TextBox { Name = "ServerUrl", MaxLength = 2048 };
        private readonly Button probe = new Button { Name = "Probe", Text = "연결 확인" };
        private readonly Label addressHelp = new Label { Name = "AddressHelp", Text = "이 설치 파일을 받은 " + Guidance.AddressSource + "를 복사해 넣으세요.\r\n파일을 다른 곳에서 받았다면 관리자에게 주소를 물어보세요. 주소는 http:// 또는 https://로 시작합니다.", ForeColor = Color.DimGray };
        private readonly Label status = new Label { Name = "Status", Text = "CLI 설치 상태를 확인하고 있습니다…", BackColor = Color.FromArgb(242, 245, 249) };
        private readonly ProgressBar progress = new ProgressBar { Name = "Progress", Visible = false };
        private readonly Button install = new Button { Name = "Install", Text = "설치" };
        private readonly Button remove = new Button { Name = "Remove", Text = "CLI 제거" };
        private readonly Label notes = new Label { Name = "Notes", Text = "설치 후 새 터미널에서 miy auth login 으로 로그인하세요.\r\nCLI를 제거해도 서버 설정과 로그인 정보는 보존됩니다.", ForeColor = Color.DimGray };
        private const string NoServer = "연결된 서버가 없습니다. 아래에 서버 주소를 입력하세요.";
        private Dictionary<string, object> settings;
        private Dictionary<string, object> installation;
        private bool busy;
        private bool configurationReady;
        private bool installationReady;
        private readonly bool renderOnly;

        private sealed class HelperResult
        {
            internal Reply Reply;
            internal string Error;
            internal bool Success { get { return Reply != null && Reply.Code == 0; } }
        }
        private sealed class Inspection
        {
            internal HelperResult Installation;
            internal HelperResult Settings;
        }

        internal SetupForm(Package package, bool renderOnly)
            : this(package, renderOnly, Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), @"Programs\miy\bin"), new Display()) { }

        // Only the read-only native renderer supplies a fixture directory.
        // The interactive installer always uses the fixed per-user directory.
        private SetupForm(Package package, bool renderOnly, string installDirectory, Display display)
        {
            this.package = package; this.renderOnly = renderOnly; this.installDirectory = installDirectory; this.display = display;
            Text = "MIY CLI 설치 · Windows x64";
            Font = display.TextFont(9.5F, FontStyle.Regular);
            title.Font = display.TextFont(17, FontStyle.Bold);
            version.Text = "Windows x64 · CLI " + Json.Text(package.Metadata, "version") + " · 현재 사용자 계정에 설치";
            status.Padding = new Padding(display.Px(9));
            // Fit sizes the window from its contents, so neither Windows Forms nor the user has to.
            AutoScaleMode = AutoScaleMode.None;
            FormBorderStyle = FormBorderStyle.FixedSingle; MaximizeBox = false;
            StartPosition = FormStartPosition.CenterScreen;
            BackColor = Color.White;
            page.Controls.AddRange(new Control[] { title, version, existing, addressLabel, server, probe, addressHelp, status, progress, remove, install, notes });
            Controls.Add(page);
            EventHandler refit = delegate { Fit(); };
            existing.TextChanged += refit; status.TextChanged += refit;
            probe.Click += async delegate { await Probe(); };
            install.Click += async delegate { await Install(); };
            remove.Click += async delegate { await Remove(); };
            server.TextChanged += delegate { UpdateControls(); };
            FormClosing += delegate(object sender, FormClosingEventArgs args) { if (busy) { args.Cancel = true; status.Text = "작업이 끝날 때까지 기다려 주세요. 파일 교체 중에는 창을 닫을 수 없습니다."; } };
            Shown += async delegate { if (!renderOnly) await Inspect(); };
            UpdateControls();
            Fit();
        }
        // Gives the window the size its text needs, inside the usable part of the screen.
        private void Fit()
        {
            Rectangle area = display.Area(this);
            Size frame = SizeFromClientSize(Size.Empty);
            int width = Math.Min(display.Px(760), area.Width - frame.Width), limit = area.Height - frame.Height;
            page.SuspendLayout();
            page.AutoScrollPosition = Point.Empty;
            int height = Arrange(width);
            bool scrolls = height > limit;
            if (scrolls) height = Arrange(width - SystemInformation.VerticalScrollBarWidth);
            page.AutoScrollMinSize = new Size(0, scrolls ? height : 0);
            page.AutoScroll = scrolls;
            ClientSize = new Size(width, Math.Min(height, limit));
            page.ResumeLayout(true);
            if (IsHandleCreated) // A longer message must not push the window off the screen.
                Location = new Point(Math.Max(area.Left, Math.Min(Left, area.Right - Width)), Math.Max(area.Top, Math.Min(Top, area.Bottom - Height)));
        }
        // Stacks the controls from the top and returns the height they need.
        private int Arrange(int width)
        {
            int left = display.Px(24), inner = width - 2 * left, top = display.Px(18);
            top = Place(title, left, top, inner, 0) + display.Px(4);
            top = Place(version, left, top, inner, 0) + display.Px(14);
            top = Place(existing, left, top, inner, 0) + display.Px(12);
            top = Place(addressLabel, left, top, inner, 0) + display.Px(4);
            Size check = ButtonSize(probe.Text);
            int row = Math.Max(server.Height, check.Height);
            server.SetBounds(left, top + (row - server.Height) / 2, inner - check.Width - display.Px(10), server.Height);
            probe.SetBounds(left + inner - check.Width, top, check.Width, row);
            top += row + display.Px(6);
            top = Place(addressHelp, left, top, inner, 0) + display.Px(12);
            // Most messages have up to three lines; reserving them keeps the window steady.
            top = Place(status, left, top, inner, 3 * status.Font.Height + status.Padding.Vertical) + display.Px(6);
            progress.SetBounds(left, top, inner, display.Px(7));
            top += progress.Height + display.Px(8);
            Size action = ButtonSize("복구 설치"), removal = ButtonSize(remove.Text); // The longest text of the install button.
            install.SetBounds(left + inner - action.Width, top, action.Width, action.Height);
            remove.SetBounds(install.Left - display.Px(8) - removal.Width, top, removal.Width, action.Height);
            top = Place(notes, left, top + action.Height + display.Px(12), inner, 0);
            return top + display.Px(18);
        }
        private static int Place(Label label, int left, int top, int width, int minimum)
        {
            label.SetBounds(left, top, width, Math.Max(minimum, label.GetPreferredSize(new Size(width, 0)).Height));
            return label.Bottom;
        }
        private Size ButtonSize(string text)
        {
            Size size = TextRenderer.MeasureText(text, Font);
            return new Size(Math.Max(display.Px(112), size.Width + display.Px(24)), Math.Max(display.Px(34), size.Height + display.Px(12)));
        }
        private void UpdateControls()
        {
            bool editable = !busy && configurationReady;
            bool present = Json.Flag(installation, "present");
            bool current = Json.Flag(installation, "current");
            bool recovery = Json.Flag(installation, "recoveryRequired");
            bool hasServer = !String.IsNullOrWhiteSpace(server.Text);
            server.Enabled = editable;
            probe.Enabled = editable && hasServer;
            install.Enabled = editable && installationReady && !current && hasServer;
            remove.Enabled = !busy && installationReady && (present || recovery);
            install.Text = recovery ? "복구 설치" : present && !current ? "업데이트" : "설치";
            progress.Visible = busy; progress.Style = busy ? ProgressBarStyle.Marquee : ProgressBarStyle.Blocks;
            UseWaitCursor = busy;
        }
        private HelperResult Invoke(Dictionary<string, object> request)
        {
            try
            {
                Reply reply = package.Run(request);
                return new HelperResult { Reply = reply, Error = reply.Code == 0 ? null : reply.Error };
            }
            catch (Exception error) { return new HelperResult { Error = Guidance.For(error) }; }
        }
        private Inspection ReadState()
        {
            // Installation ownership and settings are independent: damaged
            // configuration must not prevent removal of an owned CLI.
            return new Inspection {
                Installation = Invoke(new Dictionary<string, object> { { "action", "installation" }, { "installDir", installDirectory } }),
                Settings = Invoke(new Dictionary<string, object> { { "action", "inspect" } })
            };
        }
        private string ApplyState(Inspection snapshot, bool prefillServer)
        {
            installationReady = snapshot.Installation.Success;
            installation = installationReady ? snapshot.Installation.Reply.Data : null;
            configurationReady = snapshot.Settings.Success;
            settings = configurationReady ? snapshot.Settings.Reply.Data : null;
            string origin = Json.Text(settings, "activeOrigin");
            existing.Text = !configurationReady ? "기존 서버 설정을 확인하지 못했습니다. CLI가 설치되어 있으면 제거할 수 있습니다." : origin.Length > 0 ? "현재 서버: " + origin : NoServer;
            if (prefillServer) server.Text = origin; // Only a real saved selection may prefill this field.
            UpdateControls();
            string error = snapshot.Installation.Error ?? "";
            if (!String.IsNullOrEmpty(snapshot.Settings.Error)) error += (error.Length > 0 ? "\r\n\r\n" : "") + snapshot.Settings.Error;
            return error;
        }
        private string DefaultStatus()
        {
            if (Json.Flag(installation, "recoveryRequired")) return "이전 설치가 완료되지 않았습니다. 서버 주소를 확인하고 복구 설치를 진행하세요.";
            if (Json.Flag(installation, "current")) return "MIY CLI " + Json.Text(package.Metadata, "version") + "이 설치되어 있습니다.\r\n새 터미널에서 miy auth login 으로 로그인할 수 있습니다.";
            if (Json.Flag(installation, "present")) return "설치된 CLI를 이 설치 파일의 버전으로 업데이트할 수 있습니다. 서버 주소를 확인하세요.";
            return "서버 주소를 입력한 뒤 설치를 누르세요. 연결 상태를 먼저 확인합니다.";
        }
        private void SetStatus(string message, bool failed)
        {
            status.ForeColor = failed ? Color.DarkRed : Color.Black;
            status.Text = message;
        }
        private async Task RefreshState(bool prefillServer, string message, string operationError)
        {
            Inspection snapshot = await Task.Run(delegate { return ReadState(); });
            string inspectionError = ApplyState(snapshot, prefillServer);
            string error = operationError ?? "";
            if (inspectionError.Length > 0 && inspectionError != error) error += (error.Length > 0 ? "\r\n\r\n" : "") + inspectionError;
            if (String.IsNullOrEmpty(operationError) && error.Length > 0 && !String.IsNullOrEmpty(message)) error = message + "\r\n\r\n" + error;
            SetStatus(error.Length > 0 ? error : message ?? DefaultStatus(), error.Length > 0);
        }
        private async Task Perform(Func<Task> action, string message)
        {
            if (busy) return;
            busy = true; SetStatus(message, false); UpdateControls();
            try { await action(); }
            catch (Exception error) { SetStatus(Guidance.For(error), true); }
            finally { busy = false; UpdateControls(); }
        }
        private async Task Inspect()
        {
            await Perform(async delegate { await RefreshState(true, null, null); }, "CLI 설치 상태와 서버 설정을 확인하고 있습니다…");
        }
        private async Task Probe()
        {
            if (!probe.Enabled) return;
            string origin = server.Text;
            await Perform(async delegate {
                HelperResult result = await Task.Run(delegate { return Invoke(new Dictionary<string, object> { { "action", "probe" }, { "server", origin } }); });
                SetStatus(result.Success ? "연결 확인 완료: " + Json.Text(result.Reply.Data, "origin") + "\r\nMIY CLI와 호환되는 서버입니다." : result.Error, !result.Success);
            }, "서버 연결을 확인하고 있습니다…");
        }
        private async Task Install()
        {
            if (!install.Enabled) return;
            Dictionary<string, object> request = new Dictionary<string, object> {
                { "action", "install" }, { "server", server.Text }, { "installDir", installDirectory }, { "addToPath", true },
                { "autoSelectContext", true }, { "expectedConfigHash", Json.Text(settings, "configHash") }
            };
            await Perform(async delegate {
                HelperResult result = await Task.Run(delegate { return Invoke(request); });
                string message = result.Success ? "설치 완료 · 서버: " + Json.Text(result.Reply.Data, "origin") + "\r\n새 터미널에서 miy auth login 으로 로그인하세요." : null;
                // A configuration error can occur after the binary commit.
                // Always reread disk state, without hiding the original error.
                await RefreshState(false, message, result.Error);
            }, "서버 확인 → CLI 설치 → 서버 설정 등록 중입니다…");
        }
        private async Task Remove()
        {
            if (!remove.Enabled) return;
            if (MessageBox.Show(this, "MIY CLI를 제거할까요?\r\n\r\n서버 설정, 로그인 정보, 프로젝트와 백업은 보존됩니다.", "MIY CLI 제거", MessageBoxButtons.YesNo, MessageBoxIcon.Question) != DialogResult.Yes) return;
            await Perform(async delegate {
                HelperResult result = await Task.Run(delegate { return Invoke(new Dictionary<string, object> { { "action", "uninstall" }, { "installDir", installDirectory }, { "removeFromPath", true } }); });
                await RefreshState(false, result.Success ? "CLI 제거 완료. 서버 설정과 로그인 정보는 보존했습니다." : null, result.Error);
            }, "CLI를 제거하고 있습니다…");
        }
        private void Capture(string output)
        {
            Show(); Application.DoEvents();
            if (!String.IsNullOrEmpty(output))
                using (Bitmap bitmap = new Bitmap(Width, Height)) { DrawToBitmap(bitmap, new Rectangle(Point.Empty, Size)); bitmap.Save(output, System.Drawing.Imaging.ImageFormat.Png); }
        }
        private static int CountControls<T>(Control root) where T : Control
        {
            int count = 0;
            foreach (Control child in root.Controls) { if (child is T) count++; count += CountControls<T>(child); }
            return count;
        }
        // Lists controls whose text is cut off, that the user cannot reach, or that cover each other.
        private static void FindLayoutProblems(Control parent, List<string> problems)
        {
            ScrollableControl scroller = parent as ScrollableControl;
            bool scrolls = scroller != null && scroller.AutoScroll && scroller.VerticalScroll.Visible;
            if (scroller != null && scroller.HorizontalScroll.Visible) problems.Add(parent.Name + " needs horizontal scrolling");
            foreach (Control child in parent.Controls)
            {
                if (!child.Visible) continue;
                if (child.Left < 0 || child.Right > parent.ClientSize.Width || (!scrolls && (child.Top < 0 || child.Bottom > parent.ClientSize.Height)))
                    problems.Add(child.Name + " " + child.Bounds + " is outside " + parent.ClientSize);
                foreach (Control other in parent.Controls)
                    if (other.Visible && parent.Controls.IndexOf(other) > parent.Controls.IndexOf(child) && other.Bounds.IntersectsWith(child.Bounds))
                        problems.Add(child.Name + " covers " + other.Name);
                Size room = child.ClientSize - child.Padding.Size;
                if (child is Button) room -= new Size(8, 6); // The themed border and focus frame.
                Size text = TextRenderer.MeasureText(child.Text, child.Font);
                if (child is Label && text.Width > room.Width)
                    text = TextRenderer.MeasureText(child.Text, child.Font, new Size(room.Width, Int32.MaxValue), TextFormatFlags.WordBreak | TextFormatFlags.TextBoxControl);
                if (child is TextBox) text = new Size(0, child.Font.Height); // Long addresses scroll inside the field.
                if ((child is Label || child is Button || child is TextBox) && (text.Width > room.Width || text.Height > room.Height))
                    problems.Add(child.Name + " text " + text + " is larger than " + room);
                FindLayoutProblems(child, problems);
            }
        }
        internal void Render(string output)
        {
            settings = new Dictionary<string, object>(); installation = new Dictionary<string, object>();
            configurationReady = true; installationReady = true;
            existing.Text = NoServer;
            SetStatus(DefaultStatus(), false); UpdateControls();
            Capture(output);
            if (server.Text.Length != 0 || install.Enabled || remove.Enabled) throw new SetupError("A fresh installer must have a blank server field and disabled install/remove buttons.");
            Hide();
        }
        internal static void RenderState(Package package, Dictionary<string, object> request, string output)
        {
            // This mode only inspects fixture files and renders the production
            // controls. It cannot install, remove, or rewrite configuration.
            string directory = Json.Text(request, "installDir");
            if (String.IsNullOrWhiteSpace(directory)) throw new SetupError("A native UI fixture installation directory is required.");
            Display display = request.ContainsKey("scale") ? new Display(Convert.ToInt32(request["scale"]), new Size(Convert.ToInt32(request["areaWidth"]), Convert.ToInt32(request["areaHeight"]))) : new Display();
            using (SetupForm form = new SetupForm(package, true, directory, display))
            {
                string error = form.ApplyState(form.ReadState(), true);
                form.SetStatus(error.Length == 0 ? form.DefaultStatus() : error, error.Length != 0);
                if (request.ContainsKey("serverOverride")) form.server.Text = Json.Text(request, "serverOverride");
                if (request.ContainsKey("failure")) form.SetStatus(Json.Text(request, "failure"), true);
                form.busy = Json.Flag(request, "busy"); form.UpdateControls();
                form.Capture(Json.Text(request, "screenshot"));
                List<string> problems = new List<string>();
                FindLayoutProblems(form, problems);
                if (!display.Area(form).Contains(new Rectangle(display.Area(form).Location, form.Size))) problems.Add("window " + form.Size + " is larger than the screen area " + display.Area(form));
                Json.Write(output, new { ok = true, data = new {
                    installEnabled = form.install.Enabled, removeEnabled = form.remove.Enabled,
                    serverEnabled = form.server.Enabled, probeEnabled = form.probe.Enabled,
                    server = form.server.Text, installText = form.install.Text,
                    present = Json.Flag(form.installation, "present"), current = Json.Flag(form.installation, "current"),
                    recoveryRequired = Json.Flag(form.installation, "recoveryRequired"),
                    configurationReady = form.configurationReady, installationReady = form.installationReady,
                    busy = form.busy, error = error, layoutProblems = problems,
                    buttonCount = CountControls<Button>(form), textBoxCount = CountControls<TextBox>(form), checkBoxCount = CountControls<CheckBox>(form)
                } });
                form.busy = false; form.Hide();
            }
        }
    }

    internal static class Program
    {
        [STAThread]
        private static int Main(string[] args)
        {
            string resultPath = null;
            try
            {
                // A relative override is relative to the caller, never to the
                // disposable extraction directory used by helper processes.
                string configDirectory = Environment.GetEnvironmentVariable("MIY_CONFIG_DIR");
                if (!String.IsNullOrEmpty(configDirectory)) Environment.SetEnvironmentVariable("MIY_CONFIG_DIR", Path.GetFullPath(configDirectory));
                Application.EnableVisualStyles();
                Application.SetCompatibleTextRenderingDefault(false);
                using (Package package = new Package())
                {
                    // Test automation uses the same packaged bridge, hashes and
                    // validation as the GUI. No capability or integrity bypass.
                    if (args.Length == 2 && args[0] == "--verify")
                    {
                        resultPath = args[1]; Json.Write(resultPath, package.Metadata); return 0;
                    }
                    if (args.Length == 3 && args[0] == "--bridge")
                    {
                        resultPath = args[2];
                        if (new FileInfo(args[1]).Length > 1048576) throw new SetupError("Installer request is too large.");
                        Reply reply = package.Run(Json.Parse(File.ReadAllText(args[1], new UTF8Encoding(false, true))));
                        Json.Write(resultPath, reply.Envelope); return reply.Code;
                    }
                    if (args.Length == 3 && args[0] == "--render-state")
                    {
                        resultPath = args[2];
                        if (new FileInfo(args[1]).Length > 1048576) throw new SetupError("Native UI fixture request is too large.");
                        SetupForm.RenderState(package, Json.Parse(File.ReadAllText(args[1], new UTF8Encoding(false, true))), resultPath);
                        return 0;
                    }
                    if (args.Length == 2 && args[0] == "--render")
                    {
                        using (SetupForm form = new SetupForm(package, true)) form.Render(args[1]);
                        return 0;
                    }
                    if (args.Length != 0) return 2;
                    using (SetupForm form = new SetupForm(package, false)) Application.Run(form);
                }
                return 0;
            }
            catch (Exception error)
            {
                string message = error is SetupError ? error.Message : "설치 프로그램을 시작하지 못했습니다.\r\n디스크 여유 공간과 사용자 임시 폴더의 권한을 확인하고 다시 실행하세요.";
                if (resultPath != null)
                {
                    try { Json.Write(resultPath, new { ok = false, error = new { code = 7, message = message } }); } catch { }
                }
                else if (args.Length == 0) MessageBox.Show(message, "MIY CLI 설치", MessageBoxButtons.OK, MessageBoxIcon.Error);
                return 7;
            }
        }
    }
}
