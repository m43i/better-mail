[Setup]
AppId={{B1E3D051-21A2-4C71-BBCF-1F49759E370A}
AppName=Better Mail
AppVersion={#Version}
DefaultDirName={localappdata}\Programs\Better Mail
PrivilegesRequired=lowest
ChangesAssociations=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\..\dist\out
OutputBaseFilename=better-mail-windows-x86_64-setup
SetupIconFile=..\icons\better-mail.ico
UninstallDisplayIcon={app}\better-mail.ico
Compression=lzma2
SolidCompression=yes
#ifdef Sign
SignTool=signtool
SignedUninstaller=yes
#endif
[Files]
Source: "..\..\target\release\better-mail.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\icons\better-mail.ico"; DestDir: "{app}"; Flags: ignoreversion
[Icons]
Name: "{userprograms}\Better Mail"; Filename: "{app}\better-mail.exe"; IconFilename: "{app}\better-mail.ico"; AppUserModelID: "com.bettermail.Desktop"

[Registry]
Root: HKCU; Subkey: "Software\Classes\BetterMail.Url.Mailto"; ValueType: string; ValueData: "Better Mail"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\BetterMail.Url.Mailto"; ValueType: string; ValueName: "URL Protocol"
Root: HKCU; Subkey: "Software\Classes\BetterMail.Url.Mailto\DefaultIcon"; ValueType: string; ValueData: "{app}\better-mail.ico"
Root: HKCU; Subkey: "Software\Classes\BetterMail.Url.Mailto\shell\open\command"; ValueType: string; ValueData: """{app}\better-mail.exe"" ""%1"""
Root: HKCU; Subkey: "Software\Better Mail\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Better Mail"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Better Mail\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Better Mail desktop client"
Root: HKCU; Subkey: "Software\Better Mail\Capabilities\URLAssociations"; ValueType: string; ValueName: "mailto"; ValueData: "BetterMail.Url.Mailto"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Better Mail"; ValueData: "Software\Better Mail\Capabilities"; Flags: uninsdeletevalue
