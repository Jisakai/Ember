#define Version GetFileVersion(Stage + "\Ember\ember.exe")
[Setup]
AppId={{FCFC86B2-6D35-45A2-B6F1-87A46C57814E}
AppName=Ember
AppVersion={#Version}
AppPublisher=Ember contributors
AppPublisherURL=https://github.com/Jisakai/Ember
AppSupportURL=https://github.com/Jisakai/Ember/issues
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=target
SetupIconFile=target\setup-icon.ico
UninstallDisplayIcon={app}\ember.exe
WizardStyle=modern
DisableProgramGroupPage=yes
DisableDirPage=no
Compression=zip/6
SolidCompression=no
CloseApplications=yes
RestartApplications=yes
#ifdef Sandbox
DefaultDirName={src}\test-install\Ember
OutputBaseFilename=Ember-Installer-Test
CreateUninstallRegKey=no
UsePreviousAppDir=no
UsePreviousTasks=no
#else
DefaultDirName={localappdata}\Programs\Ember
OutputBaseFilename=Ember-Setup-x64
#endif

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts"

[Files]
Source: "{#Stage}\Ember\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
#ifdef Sandbox
Name: "{src}\test-install\Programs\Ember"; Filename: "{app}\ember.exe"; WorkingDir: "{app}"
Name: "{src}\test-install\Desktop\Ember"; Filename: "{app}\ember.exe"; WorkingDir: "{app}"; Tasks: desktopicon
#else
Name: "{userprograms}\Ember"; Filename: "{app}\ember.exe"; WorkingDir: "{app}"
Name: "{userdesktop}\Ember"; Filename: "{app}\ember.exe"; WorkingDir: "{app}"; Tasks: desktopicon
#endif

[UninstallDelete]
Type: filesandordirs; Name: "{app}\Downloads"
#ifndef Sandbox
Type: filesandordirs; Name: "{localappdata}\Ember\Downloads"
#endif

[Run]
#ifndef Sandbox
Filename: "{app}\ember.exe"; Description: "Launch Ember"; Flags: nowait postinstall
#endif
