using System;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.IO;
using System.Reflection;
using System.Collections.Generic;
using System.Linq;
using System.Security.Cryptography;
using System.Web.Script.Serialization;
using System.Runtime.InteropServices;
using System.Windows.Forms;
using Microsoft.Win32;

namespace WrenSetup
{
    internal static class SetupProgram
    {
        [STAThread]
        public static int Main(string[] args)
        {
            try { return Run(args); }
            catch (Exception ex) {
                if (!args.Any(a => a == "--silent" || a == "/S")) MessageBox.Show(ex.Message, "Wren Setup failed", MessageBoxButtons.OK, MessageBoxIcon.Error);
                return 1;
            }
        }
        private static int Run(string[] args)
        {
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);

            bool silent = false;
            bool uninstall = false;
            bool noLaunch = false;
            bool integrations = true;
            string customDir = null;
            string waitFor = null;

            if (args != null)
            {
                for (int i = 0; i < args.Length; i++)
                {
                    string a = args[i];
                    if (string.Equals(a, "--silent", StringComparison.OrdinalIgnoreCase) || string.Equals(a, "/S", StringComparison.OrdinalIgnoreCase))
                        silent = true;
                    else if (string.Equals(a, "--uninstall", StringComparison.OrdinalIgnoreCase) || string.Equals(a, "/uninstall", StringComparison.OrdinalIgnoreCase))
                        uninstall = true;
                    else if (a == "--wait-for" && i + 1 < args.Length) waitFor = args[++i];
                    else if (a == "--no-integrations") integrations = false;
                    else if (string.Equals(a, "--no-launch", StringComparison.OrdinalIgnoreCase))
                        noLaunch = true;
                    else if (string.Equals(a, "--dir", StringComparison.OrdinalIgnoreCase) && i + 1 < args.Length)
                        customDir = args[++i];
                    else throw new IOException("Unknown or incomplete setup option: " + a);
                }
            }

            string installDir = customDir ?? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", "Wren");

            if (uninstall)
            {
                if (customDir == null)
                {
                    using (var key = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\Wren"))
                        installDir = key == null ? Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location) : (string)key.GetValue("InstallLocation", installDir);
                }
                installDir = Path.GetFullPath(installDir);
                if (waitFor != null)
                {
                    string[] identity = waitFor.Split(':');
                    if (identity.Length != 2) throw new IOException("Invalid uninstall launcher identity.");
                    try
                    {
                        using (var launcher = Process.GetProcessById(int.Parse(identity[0])))
                        {
                            if (launcher.StartTime.ToUniversalTime().Ticks == long.Parse(identity[1]) && !launcher.WaitForExit(10000))
                                throw new IOException("The uninstall launcher has not exited. Retry uninstall from the original setup file.");
                        }
                    }
                    catch (ArgumentException) { /* Launcher already exited. */ }
                }
                string self = Assembly.GetExecutingAssembly().Location;
                if (string.Equals(Path.GetDirectoryName(self), installDir, StringComparison.OrdinalIgnoreCase))
                {
                    string helper = Path.Combine(Path.GetTempPath(), "Wren-Uninstall-" + Guid.NewGuid().ToString("N") + ".exe");
                    File.Copy(self, helper);
                    string identity; using (var current = Process.GetCurrentProcess()) identity = current.Id + ":" + current.StartTime.ToUniversalTime().Ticks;
                    Process.Start(new ProcessStartInfo { FileName = helper, Arguments = "--wait-for " + identity + " --uninstall --dir \"" + installDir.TrimEnd('\\') + "\"" + (silent ? " --silent" : "") + (integrations ? "" : " --no-integrations"), UseShellExecute = false, WindowStyle = ProcessWindowStyle.Hidden });
                    return 0;
                }
                PerformUninstall(installDir, silent, integrations);
                return 0;
            }

            if (silent)
            {
                PerformInstall(installDir, createDesktopShortcut: true, launchAfter: !noLaunch, integrations: integrations);
                return 0;
            }

            using (var form = new SetupWizardForm(installDir))
            {
                Application.Run(form);
            }

            return 0;
        }

        public static void PerformInstall(string installDir, bool createDesktopShortcut, bool launchAfter, bool integrations = true)
        {
            installDir = Path.GetFullPath(installDir);
            if (string.Equals(installDir.TrimEnd(Path.DirectorySeparatorChar), Path.GetPathRoot(installDir).TrimEnd(Path.DirectorySeparatorChar), StringComparison.OrdinalIgnoreCase))
                throw new IOException("Choose a dedicated Wren installation directory, not a drive root.");
            if (Directory.Exists(installDir) && Directory.EnumerateFileSystemEntries(installDir).Any() && !File.Exists(Path.Combine(installDir, "wren-install.json")))
                throw new IOException("Choose an empty directory or a Wren installation with an ownership manifest. Legacy installations must be preserved or moved aside first.");
            string binDir = Path.Combine(installDir, "bin");
            string appExePath = Path.Combine(installDir, "Wren.exe");
            string cliExePath = Path.Combine(binDir, "wren.exe");
            string uninstallerPath = Path.Combine(installDir, "Uninstall-Wren.exe");
            string stage = Path.Combine(installDir, ".wren-stage-" + Guid.NewGuid().ToString("N"));
            var installed = new List<string>();
            var backups = new Dictionary<string, string>();
            string manifestPath = Path.Combine(installDir, "wren-install.json");
            string oldManifest = File.Exists(manifestPath) ? File.ReadAllText(manifestPath) : null;
            if (oldManifest != null)
            {
                var ownership = new JavaScriptSerializer().Deserialize<Dictionary<string, string>>(oldManifest);
                if (ownership == null || ownership.Count != 3 || new[] { "Wren.exe", "bin/wren.exe", "Uninstall-Wren.exe" }.Any(p => !ownership.ContainsKey(p)))
                    throw new IOException("Invalid installation ownership manifest. Preserve it and repair the installation before upgrading.");
            }
            string configurationPath = Path.Combine(installDir, "wren-configuration-backup.json");
            byte[] oldConfiguration = File.Exists(configurationPath) ? File.ReadAllBytes(configurationPath) : null;
            var configuration = integrations ? new IntegrationSnapshot(createDesktopShortcut) : null;
            if (configuration != null)
            {
                string uninstallRoot = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\Wren";
                var previous = configuration.Registry[uninstallRoot];
                if (previous != null && (!previous.Values.ContainsKey("InstallLocation") || !string.Equals(previous.Values["InstallLocation"] as string, installDir, StringComparison.OrdinalIgnoreCase)))
                    throw new IOException("Another Wren installation owns the Installed Apps entry. Uninstall it before changing directories.");
                var shell = configuration.Registry[@"Software\Classes\SystemFileAssociations\.wav\shell\TranscribeWithWren"];
                if (shell != null && (!shell.Children.ContainsKey("command") || !shell.Children["command"].Values.ContainsKey("") || !string.Equals(shell.Children["command"].Values[""] as string, "\"" + appExePath + "\" \"%1\"", StringComparison.OrdinalIgnoreCase)))
                    throw new IOException("The WAV context-menu registration belongs to another installation. Preserve or remove it before installing.");
            }
            bool committed = false, recovered = true, configurationTouched = false;
            try
            {
                Directory.CreateDirectory(installDir); Directory.CreateDirectory(binDir); Directory.CreateDirectory(stage);
                ExtractEmbeddedPayload("Wren.exe", Path.Combine(stage, "Wren.exe"));
                ExtractEmbeddedPayload("wren.exe", Path.Combine(stage, "cli.exe"));
                File.Copy(Assembly.GetExecutingAssembly().Location, Path.Combine(stage, "setup.exe"));
                var sources = new[] { "Wren.exe", "cli.exe", "setup.exe" };
                var targets = new[] { appExePath, cliExePath, uninstallerPath };
                for (int i = 0; i < targets.Length; i++)
                {
                    string target = targets[i];
                    if (File.Exists(target))
                    {
                        // No process-name killing. Locked files fail and leave a recoverable install.
                        string backup = Path.Combine(stage, "backup-" + i);
                        File.Replace(Path.Combine(stage, sources[i]), target, backup);
                        backups.Add(target, backup);
                    }
                    else File.Move(Path.Combine(stage, sources[i]), target);
                    installed.Add(target);
                }
                var manifest = targets.ToDictionary(t => RelativeInstallPath(installDir, t), t => HashFile(t));


                if (integrations)
                {
                    File.WriteAllText(Path.Combine(installDir, "wren-configuration-backup.json"), new JavaScriptSerializer().Serialize(configuration));
                    configurationTouched = true;
            // Create Start Menu shortcut
            string startMenuDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), "Wren");
            Directory.CreateDirectory(startMenuDir);
            CreateShortcut(Path.Combine(startMenuDir, "Wren.lnk"), appExePath, "", "Wren 1.7.5 — Fast Local Voice Dictation for Windows");

            if (createDesktopShortcut)
            {
                string desktopDir = Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory);
                CreateShortcut(Path.Combine(desktopDir, "Wren.lnk"), appExePath, "", "Wren 1.7.5 — Fast Local Voice Dictation for Windows");
            }

            // URI-triggered recording is intentionally not registered. Local CLI automation uses per-user IPC.

            // Register Windows Explorer context menu "Transcribe with Wren"
            using (RegistryKey shellKey = Registry.CurrentUser.CreateSubKey(@"Software\Classes\SystemFileAssociations\.wav\shell\TranscribeWithWren"))
            {
                if (shellKey != null)
                {
                    shellKey.SetValue("", "Transcribe with Wren");
                    shellKey.SetValue("Icon", "\"" + appExePath + "\",0");
                    using (RegistryKey cmdKey = shellKey.CreateSubKey("command"))
                    {
                        cmdKey?.SetValue("", "\"" + appExePath + "\" \"%1\"");
                    }
                }
            }

            // Add binDir to User PATH if not already present
            string userPath = Environment.GetEnvironmentVariable("PATH", EnvironmentVariableTarget.User) ?? "";
            if (!PathEntries(userPath).Contains(binDir, StringComparer.OrdinalIgnoreCase))
            {
                string updatedPath = string.IsNullOrEmpty(userPath) ? binDir : userPath.TrimEnd(';') + ";" + binDir;
                Environment.SetEnvironmentVariable("PATH", updatedPath, EnvironmentVariableTarget.User);
            }

            // Register in Windows "Installed Apps" (Add/Remove Programs)
            using (RegistryKey uninstKey = Registry.CurrentUser.CreateSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\Wren"))
            {
                if (uninstKey != null)
                {
                    uninstKey.SetValue("DisplayName", "Wren");
                    uninstKey.SetValue("DisplayVersion", "1.7.5");
                    uninstKey.SetValue("Publisher", "Wren Voice Labs");
                    uninstKey.SetValue("DisplayIcon", appExePath);
                    uninstKey.SetValue("InstallLocation", installDir);
                    uninstKey.SetValue("UninstallString", "\"" + uninstallerPath + "\" --uninstall --dir \"" + installDir.TrimEnd('\\') + "\"");
                    uninstKey.SetValue("NoModify", 1, RegistryValueKind.DWord);
                    uninstKey.SetValue("NoRepair", 1, RegistryValueKind.DWord);
                }
            }

                }
                if (File.Exists(manifestPath)) File.Copy(manifestPath, manifestPath + ".bak", true);
                File.WriteAllText(manifestPath, new JavaScriptSerializer().Serialize(manifest));
                foreach (var pair in backups) File.Copy(pair.Value, pair.Key + ".bak", true);
                committed = true;
            }
            catch (Exception ex)
            {
                try
                {
                    if (configurationTouched) configuration.Restore();
                    foreach (string target in installed.AsEnumerable().Reverse())
                    {
                        if (backups.ContainsKey(target)) File.Copy(backups[target], target, true);
                        else File.Delete(target);
                    }
                    if (oldManifest != null) File.WriteAllText(manifestPath, oldManifest);
                    else if (File.Exists(manifestPath)) File.Delete(manifestPath);
                    if (oldConfiguration != null) File.WriteAllBytes(configurationPath, oldConfiguration);
                    else if (File.Exists(configurationPath)) File.Delete(configurationPath);
                }
                catch (Exception rollback) { recovered = false; throw new IOException("Installation and rollback failed. Recovery files remain at " + stage + ". " + rollback.Message, ex); }
                throw new IOException("Installation failed; previous files and configuration were restored. Close Wren and retry. " + ex.Message, ex);
            }
            finally
            {
                if ((committed || recovered) && Directory.Exists(stage))
                {
                    foreach (string file in Directory.GetFiles(stage)) File.Delete(file);
                    Directory.Delete(stage);
                    if (!committed && oldManifest == null) { RemoveEmptyDirectory(binDir); RemoveEmptyDirectory(installDir); }
                }
            }

            if (launchAfter && File.Exists(appExePath))
            {
                Process.Start(new ProcessStartInfo
                {
                    FileName = appExePath,
                    WorkingDirectory = installDir,
                    UseShellExecute = true
                });
            }
        }

        public static void PerformUninstall(string installDir, bool silent, bool integrations = true)
        {
            installDir = Path.GetFullPath(installDir);
            string manifestPath = Path.Combine(installDir, "wren-install.json");
            if (!File.Exists(manifestPath)) throw new IOException("No Wren ownership manifest found at " + installDir + ". No files were removed.");
            var manifest = new JavaScriptSerializer().Deserialize<Dictionary<string, string>>(File.ReadAllText(manifestPath));
            var allowed = new[] { "Wren.exe", "bin/wren.exe", "Uninstall-Wren.exe" };
            if (manifest == null || manifest.Count != allowed.Length || allowed.Any(p => !manifest.ContainsKey(p)))
                throw new IOException("Invalid Wren ownership manifest. No files were removed.");
            var targets = allowed.Select(p => Path.Combine(installDir, p.Replace('/', Path.DirectorySeparatorChar))).ToArray();
            foreach (string path in targets)
                if (File.Exists(path) && !string.Equals(HashFile(path), manifest[RelativeInstallPath(installDir, path)], StringComparison.Ordinal))
                    throw new IOException("Installed file changed; preserve or repair it before uninstalling: " + path);
            // Check locks before removing any payload. No unrelated processes are terminated.
            foreach (string path in targets)
                if (File.Exists(path)) using (File.Open(path, FileMode.Open, FileAccess.ReadWrite, FileShare.None)) { }
            foreach (string path in targets) if (File.Exists(path)) File.Delete(path);
            foreach (string path in targets) if (File.Exists(path + ".bak")) File.Delete(path + ".bak");
            string bin = Path.Combine(installDir, "bin");
            if (integrations)
            {
            string userPath = Environment.GetEnvironmentVariable("PATH", EnvironmentVariableTarget.User) ?? "";
            Environment.SetEnvironmentVariable("PATH", string.Join(";", PathEntries(userPath).Where(p => !string.Equals(p.TrimEnd('\\'), bin.TrimEnd('\\'), StringComparison.OrdinalIgnoreCase))), EnvironmentVariableTarget.User);
            RemoveRegistryIfOwned(@"Software\Classes\SystemFileAssociations\.wav\shell\TranscribeWithWren", @"command", "", "\"" + Path.Combine(installDir, "Wren.exe") + "\" \"%1\"");
            RemoveRegistryIfOwned(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\Wren", "", "InstallLocation", installDir);
            RemoveShortcutIfOwned(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), "Wren.lnk"), Path.Combine(installDir, "Wren.exe"));
            string start = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), "Wren");
            RemoveShortcutIfOwned(Path.Combine(start, "Wren.lnk"), Path.Combine(installDir, "Wren.exe"));
            RemoveEmptyDirectory(start);
            }
            string configurationBackup = Path.Combine(installDir, "wren-configuration-backup.json");
            if (File.Exists(configurationBackup)) File.Delete(configurationBackup);
            File.Delete(manifestPath);
            if (File.Exists(manifestPath + ".bak")) File.Delete(manifestPath + ".bak");
            RemoveEmptyDirectory(bin); RemoveEmptyDirectory(installDir);
            if (!silent) MessageBox.Show("Wren application files were removed. Personal recordings and settings were preserved in LocalAppData/Wren.", "Wren Uninstall");
        }

        public sealed class RegistrySnapshot
        {
            public Dictionary<string, object> Values = new Dictionary<string, object>();
            public Dictionary<string, RegistryValueKind> Kinds = new Dictionary<string, RegistryValueKind>();
            public Dictionary<string, RegistrySnapshot> Children = new Dictionary<string, RegistrySnapshot>();
            public static RegistrySnapshot Capture(RegistryKey key)
            {
                if (key == null) return null;
                var result = new RegistrySnapshot();
                foreach (string name in key.GetValueNames()) { result.Values[name] = key.GetValue(name, null, RegistryValueOptions.DoNotExpandEnvironmentNames); result.Kinds[name] = key.GetValueKind(name); }
                foreach (string name in key.GetSubKeyNames()) using (var child = key.OpenSubKey(name)) result.Children[name] = Capture(child);
                return result;
            }
            public void Write(RegistryKey key)
            {
                foreach (var value in Values) key.SetValue(value.Key, value.Value, Kinds[value.Key]);
                foreach (var child in Children) using (var target = key.CreateSubKey(child.Key)) child.Value.Write(target);
            }
        }
        public sealed class IntegrationSnapshot
        {
            public string UserPath;
            public Dictionary<string, RegistrySnapshot> Registry = new Dictionary<string, RegistrySnapshot>();
            public Dictionary<string, byte[]> Shortcuts = new Dictionary<string, byte[]>();
            public IntegrationSnapshot() { }
            public IntegrationSnapshot(bool desktop)
            {
                UserPath = Environment.GetEnvironmentVariable("PATH", EnvironmentVariableTarget.User);
                foreach (string path in new[] { @"Software\Classes\SystemFileAssociations\.wav\shell\TranscribeWithWren", @"Software\Microsoft\Windows\CurrentVersion\Uninstall\Wren" })
                    using (var key = Microsoft.Win32.Registry.CurrentUser.OpenSubKey(path)) Registry[path] = RegistrySnapshot.Capture(key);
                var shortcuts = new List<string> { Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), "Wren", "Wren.lnk") };
                if (desktop) shortcuts.Add(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), "Wren.lnk"));
                foreach (string path in shortcuts) Shortcuts[path] = File.Exists(path) ? File.ReadAllBytes(path) : null;
            }
            public void Restore()
            {
                foreach (var item in Registry)
                {
                    Microsoft.Win32.Registry.CurrentUser.DeleteSubKeyTree(item.Key, false);
                    if (item.Value != null) using (var key = Microsoft.Win32.Registry.CurrentUser.CreateSubKey(item.Key)) item.Value.Write(key);
                }
                foreach (var item in Shortcuts)
                {
                    if (item.Value != null) File.WriteAllBytes(item.Key, item.Value);
                    else if (File.Exists(item.Key)) File.Delete(item.Key);
                }
                Environment.SetEnvironmentVariable("PATH", UserPath, EnvironmentVariableTarget.User);
            }
        }

        private static string[] PathEntries(string value) { return value.Split(new[] { ';' }, StringSplitOptions.RemoveEmptyEntries); }
        private static void RemoveEmptyDirectory(string path) { if (Directory.Exists(path) && !Directory.EnumerateFileSystemEntries(path).Any()) Directory.Delete(path); }
        private static string RelativeInstallPath(string root, string path) { return path.Substring(root.TrimEnd(Path.DirectorySeparatorChar).Length + 1).Replace('\\', '/'); }
        private static string HashFile(string path) { using (var sha = SHA256.Create()) using (var stream = File.OpenRead(path)) return BitConverter.ToString(sha.ComputeHash(stream)).Replace("-", ""); }
        private static void RemoveRegistryIfOwned(string root, string child, string name, string expected)
        {
            using (var key = Registry.CurrentUser.OpenSubKey(root + (child.Length > 0 ? "\\" + child : "")))
            { if (key == null || !string.Equals(key.GetValue(name) as string, expected, StringComparison.OrdinalIgnoreCase)) return; }
            Registry.CurrentUser.DeleteSubKeyTree(root, false);
        }
        private static void RemoveShortcutIfOwned(string path, string expected)
        {
            if (!File.Exists(path)) return;
            Type shellType = Type.GetTypeFromProgID("WScript.Shell");
            dynamic shell = Activator.CreateInstance(shellType);
            dynamic shortcut = shell.CreateShortcut(path);
            string target = shortcut.TargetPath;
            if (string.Equals(target, expected, StringComparison.OrdinalIgnoreCase)) File.Delete(path);
        }

        private static void ExtractEmbeddedPayload(string resourceSuffix, string targetPath)
        {
            var asm = Assembly.GetExecutingAssembly();
            foreach (string resName in asm.GetManifestResourceNames())
            {
                if (string.Equals(resName, resourceSuffix, StringComparison.Ordinal))
                {
                    using (Stream s = asm.GetManifestResourceStream(resName))
                    {
                        if (s != null)
                        {
                            using (FileStream fs = new FileStream(targetPath, FileMode.Create, FileAccess.Write))
                            {
                                s.CopyTo(fs);
                            }
                            return;
                        }
                    }
                }
            }
            throw new IOException("Missing installer payload: " + resourceSuffix);
        }

        private static void CreateShortcut(string shortcutPath, string targetExe, string arguments, string description)
        {
            try
            {
                Type shellType = Type.GetTypeFromProgID("WScript.Shell");
                if (shellType == null) throw new IOException("Windows Script Host shortcut service is unavailable.");
                dynamic shell = Activator.CreateInstance(shellType);
                dynamic shortcut = shell.CreateShortcut(shortcutPath);
                if (File.Exists(shortcutPath) && !string.Equals((string)shortcut.TargetPath, targetExe, StringComparison.OrdinalIgnoreCase))
                    throw new IOException("An existing shortcut has a different owner: " + shortcutPath);
                shortcut.TargetPath = targetExe;
                shortcut.Arguments = arguments ?? "";
                shortcut.WorkingDirectory = Path.GetDirectoryName(targetExe);
                shortcut.Description = description;
                shortcut.IconLocation = targetExe + ",0";
                shortcut.Save();
            }
            catch (Exception ex) { throw new IOException("Cannot create shortcut: " + shortcutPath, ex); }
        }
    }

    public sealed class SetupWizardForm : Form
    {
        private readonly TextBox _dirBox;
        private readonly Button _browseButton;
        private readonly CheckBox _chkDesktop;
        private readonly CheckBox _chkLaunch;
        private readonly Button _btnInstall;
        private readonly Label _statusLabel;

        public SetupWizardForm(string defaultInstallDir)
        {
            Text = "Install Wren 1.7.5 for Windows";
            Size = new Size(560, 430);
            FormBorderStyle = FormBorderStyle.FixedDialog;
            MaximizeBox = false;
            StartPosition = FormStartPosition.CenterScreen;
            BackColor = Color.FromArgb(248, 245, 239);
            ForeColor = Color.FromArgb(26, 25, 23);
            Font = new Font("Segoe UI", 9.5f, FontStyle.Regular);

            var title = new Label
            {
                Text = "Wren 1.7.5 Setup",
                Font = new Font("Georgia", 20f, FontStyle.Bold),
                AutoSize = true,
                Location = new Point(28, 24)
            };

            var subtitle = new Label
            {
                Text = "Fast, private, 100% local voice dictation and transcription for Windows.",
                ForeColor = Color.FromArgb(110, 106, 99),
                AutoSize = true,
                Location = new Point(30, 64)
            };

            var dirLabel = new Label
            {
                Text = "Installation Folder:",
                Font = new Font("Segoe UI", 9.5f, FontStyle.Bold),
                AutoSize = true,
                Location = new Point(30, 110)
            };

            _dirBox = new TextBox
            {
                Text = defaultInstallDir,
                Location = new Point(30, 136),
                Width = 370,
                Font = new Font("Segoe UI", 9.5f, FontStyle.Regular)
            };

            _browseButton = new Button
            {
                Text = "Browse...",
                Location = new Point(410, 133),
                Size = new Size(100, 30)
            };
            _browseButton.Click += (sender, e) =>
            {
                using (var picker = new FolderBrowserDialog
                {
                    Description = "Choose a dedicated Wren installation folder (empty or an existing Wren installation).",
                    ShowNewFolderButton = true,
                    SelectedPath = Directory.Exists(_dirBox.Text.Trim())
                        ? _dirBox.Text.Trim()
                        : Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData)
                })
                {
                    if (picker.ShowDialog(this) == DialogResult.OK) _dirBox.Text = picker.SelectedPath;
                }
            };
            var folderHint = new Label
            {
                Text = "Choose an empty folder or an existing Wren installation.",
                Location = new Point(30, 168),
                AutoSize = true,
                ForeColor = Color.FromArgb(110, 106, 99)
            };

            _chkDesktop = new CheckBox
            {
                Text = "Create a Desktop shortcut for Wren",
                Checked = true,
                AutoSize = true,
                Location = new Point(30, 205)
            };

            _chkLaunch = new CheckBox
            {
                Text = "Launch Wren immediately after installation",
                Checked = true,
                AutoSize = true,
                Location = new Point(30, 237)
            };

            var infoLabel = new Label
            {
                Text = "Also installs the 'wren' CLI utility, and adds 'Transcribe with Wren' for WAV files.\r\nClose Wren before installing or uninstalling.",
                ForeColor = Color.FromArgb(110, 106, 99),
                AutoSize = true,
                Location = new Point(30, 275)
            };

            _statusLabel = new Label
            {
                Text = "",
                ForeColor = Color.FromArgb(30, 142, 90),
                AutoSize = true,
                Location = new Point(30, 345)
            };

            _btnInstall = new Button
            {
                Text = "Install Wren",
                BackColor = Color.FromArgb(217, 107, 67),
                ForeColor = Color.White,
                FlatStyle = FlatStyle.Flat,
                Font = new Font("Segoe UI", 10f, FontStyle.Bold),
                Size = new Size(150, 38),
                Location = new Point(360, 335),
                Cursor = Cursors.Hand
            };
            _btnInstall.FlatAppearance.BorderSize = 0;
            _btnInstall.Click += OnInstallClicked;

            Controls.Add(title);
            Controls.Add(subtitle);
            Controls.Add(dirLabel);
            Controls.Add(_dirBox);
            Controls.Add(_browseButton);
            Controls.Add(folderHint);
            Controls.Add(_chkDesktop);
            Controls.Add(_chkLaunch);
            Controls.Add(infoLabel);
            Controls.Add(_statusLabel);
            Controls.Add(_btnInstall);
        }

        private void OnInstallClicked(object sender, EventArgs e)
        {
            string installDir = _dirBox.Text.Trim();
            if (string.IsNullOrWhiteSpace(installDir))
            {
                MessageBox.Show(this, "Choose an installation folder using Browse or enter its path.", "Wren Setup", MessageBoxButtons.OK, MessageBoxIcon.Information);
                _dirBox.Focus();
                return;
            }
            _btnInstall.Enabled = false;
            _dirBox.Enabled = _browseButton.Enabled = _chkDesktop.Enabled = _chkLaunch.Enabled = false;
            _statusLabel.Text = "Installing Wren 1.7.5...";
            _statusLabel.Refresh();

            try
            {
                SetupProgram.PerformInstall(installDir, _chkDesktop.Checked, _chkLaunch.Checked);
                _statusLabel.Text = "Installation complete!";
                Close();
            }
            catch (Exception ex)
            {
                MessageBox.Show("Installation failed: " + ex.Message, "Wren Setup Error", MessageBoxButtons.OK, MessageBoxIcon.Error);
                _btnInstall.Enabled = true;
                _dirBox.Enabled = _browseButton.Enabled = _chkDesktop.Enabled = _chkLaunch.Enabled = true;
            }
        }
    }
}
