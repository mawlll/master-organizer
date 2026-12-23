; SPDX-License-Identifier: GPL-3.0-or-later
; Installatore di Organizer per Windows (Inno Setup). Si compila con windows\crea_installatore.ps1,
; dentro un container: niente da installare sul PC.
;
; Installa per il solo utente, in %LOCALAPPDATA%\Programs\Organizer: non chiede permessi da
; amministratore. Mette la voce nel menu Start e la disinstallazione nelle app di Windows.
; I dati dell'utente (impostazioni, registro delle mosse) non si toccano, ne' installando ne' togliendo.
;
; Da fuori arrivano: /DV=<versione>  /DSorgente=<cartella del programma «a cartella»>  /DUscita=<dove scrivere>

#ifndef V
  #error Manca la versione: /DV=0.10.0
#endif
#ifndef Sorgente
  #define Sorgente "..\rilascio\cartella\Organizer"
#endif
#ifndef Uscita
  #define Uscita "..\rilascio"
#endif

[Setup]
; AppId non cambia mai: e' da questo che Windows riconosce un aggiornamento della stessa installazione
AppId={{6F0E3C52-9D1B-4E6A-A1C7-3B5D2E8F4A90}
AppName=Master Organizer
AppVersion={#V}
AppVerName=Master Organizer {#V}
AppPublisher=Master Organizer contributors
AppPublisherURL=https://master-organizer.multiutility.space
AppSupportURL=https://master-organizer.multiutility.space
DefaultDirName={localappdata}\Programs\Organizer
DefaultGroupName=Organizer
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
LicenseFile=..\LICENSE
OutputDir={#Uscita}
OutputBaseFilename=Master-Organizer-{#V}-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\Organizer.exe
UninstallDisplayName=Master Organizer {#V}
CloseApplications=yes
RestartApplications=no
ShowLanguageDialog=auto
VersionInfoVersion={#V}.0
VersionInfoProductName=Master Organizer
VersionInfoDescription=Master Organizer setup

[Languages]
; le stesse 27 lingue del programma; l'installatore parte in quella di Windows
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "it"; MessagesFile: "compiler:Languages\Italian.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "pt"; MessagesFile: "compiler:Languages\Portuguese.isl"
Name: "nl"; MessagesFile: "compiler:Languages\Dutch.isl"
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"
Name: "ro"; MessagesFile: "compiler:Languages\Romanian.isl"
Name: "cs"; MessagesFile: "compiler:Languages\Czech.isl"
Name: "sk"; MessagesFile: "compiler:Languages\Slovak.isl"
Name: "hu"; MessagesFile: "compiler:Languages\Hungarian.isl"
Name: "sv"; MessagesFile: "compiler:Languages\Swedish.isl"
Name: "da"; MessagesFile: "compiler:Languages\Danish.isl"
Name: "no"; MessagesFile: "compiler:Languages\Norwegian.isl"
Name: "fi"; MessagesFile: "compiler:Languages\Finnish.isl"
Name: "el"; MessagesFile: "compiler:Languages\Greek.isl"
Name: "bg"; MessagesFile: "compiler:Languages\Bulgarian.isl"
Name: "hr"; MessagesFile: "compiler:Languages\Croatian.isl"
Name: "sr"; MessagesFile: "compiler:Languages\SerbianCyrillic.isl"
Name: "sl"; MessagesFile: "compiler:Languages\Slovenian.isl"
Name: "lt"; MessagesFile: "compiler:Languages\Lithuanian.isl"
Name: "lv"; MessagesFile: "compiler:Languages\Latvian.isl"
Name: "et"; MessagesFile: "compiler:Languages\Estonian.isl"
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "uk"; MessagesFile: "compiler:Languages\Ukrainian.isl"
Name: "zh"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[InstallDelete]
; dalla 0.11.0 il programma e' un exe solo (Rust): le librerie della versione Python resterebbero
; orfane nella cartella. Si tolgono prima di copiare i file nuovi (una build «a cartella» le rimette)
Type: filesandordirs; Name: "{app}\_internal"
; il nome visibile e' diventato «Master Organizer»: i collegamenti col nome vecchio resterebbero doppi
Type: files; Name: "{autoprograms}\Organizer.lnk"
Type: files; Name: "{autodesktop}\Organizer.lnk"

[Files]
Source: "{#Sorgente}\*"; DestDir: "{app}"; Flags: recursesubdirs createallsubdirs ignoreversion; AfterInstall: PortaSempreAdmin

[Icons]
Name: "{autoprograms}\Master Organizer"; Filename: "{app}\Organizer.exe"
Name: "{autodesktop}\Master Organizer"; Filename: "{app}\Organizer.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Organizer.exe"; Description: "{cm:LaunchProgram,Master Organizer}"; Flags: nowait postinstall skipifsilent
; aggiornamento dal programma stesso (versione/aggiorna.rs): silenzioso, e alla fine lo riapre
Filename: "{app}\Organizer.exe"; Flags: nowait runasoriginaluser; Check: RiapriDopo

[Code]
// Lancio con /RIAVVIA=1 = l'aggiornamento parte da Organizer stesso: finito, lo riapre lui.
function RiapriDopo: Boolean;
begin
  Result := ExpandConstant('{param:RIAVVIA|0}') = '1';
end;

// La voce «Apri con Organizer» del tasto destro la scrive il programma (Impostazioni), non
// l'installatore. Togliendo il programma si toglie anche lei, altrimenti resterebbe una voce di
// menu che non apre niente; ma SOLO se lancia l'exe di questa cartella: chi usa anche il file
// unico e ha messo la voce da li' la tiene.
procedure TogliVoceDiMenu(Chiave: String);
var
  Comando: String;
begin
  if RegQueryStringValue(HKCU, Chiave + '\command', '', Comando) then
    if Pos(Lowercase(ExpandConstant('{app}')), Lowercase(Comando)) > 0 then
      RegDeleteKeyIncludingSubkeys(HKCU, Chiave);
end;

// Fino alla 0.27.0 «sempre come amministratore» era la voce di Windows RUNASADMIN su questo exe, che
// ferma i lavori pianificati e l'avvio a fine installazione (errore 740). Diventa la scelta del
// programma, come fa lui alla prima apertura (core/admin.rs): prima si scrive, poi si toglie la voce.
// Dopo ogni file copiato, quindi appena c'e' l'exe nuovo e prima di [Run]: se l'installazione si
// interrompe prima, la versione vecchia tiene la sua voce. Ripeterla non cambia niente.
procedure PortaSempreAdmin;
var
  Exe, Layers, Valore: String;
begin
  if Pos('ORGANIZER.EXE', Uppercase(CurrentFileName)) = 0 then Exit;
  Exe := ExpandConstant('{app}\Organizer.exe');
  Layers := 'Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers';
  if not RegQueryStringValue(HKCU, Layers, Exe, Valore) then Exit;
  if Pos('RUNASADMIN', Valore) = 0 then Exit;
  if not RegWriteStringValue(HKCU, 'Software\Master Organizer\SempreAdmin', Exe, '1') then Exit;
  StringChangeEx(Valore, 'RUNASADMIN', '', True);
  StringChangeEx(Valore, '  ', ' ', True);
  Valore := Trim(Valore);
  if (Valore = '') or (Valore = '~') then
    RegDeleteValue(HKCU, Layers, Exe)
  else
    RegWriteStringValue(HKCU, Layers, Exe, Valore);
end;


procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    TogliVoceDiMenu('Software\Classes\Directory\shell\Organizer');
    TogliVoceDiMenu('Software\Classes\Directory\Background\shell\Organizer');
    // la scelta «sempre come amministratore» di questo exe (un'altra copia tiene la sua)
    RegDeleteValue(HKCU, 'Software\Master Organizer\SempreAdmin', ExpandConstant('{app}\Organizer.exe'));
    RegDeleteKeyIfEmpty(HKCU, 'Software\Master Organizer\SempreAdmin');
    RegDeleteKeyIfEmpty(HKCU, 'Software\Master Organizer');
  end;
end;

[UninstallRun]
; i controlli pianificati dal programma chiamano questo exe: senza di lui darebbero errore ogni giorno.
; Si tolgono solo quelli che lanciano l'exe di QUESTA cartella: chi usa anche il file unico tiene i suoi
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -NonInteractive -Command ""Get-ScheduledTask -TaskPath '\Organizer\' -ErrorAction SilentlyContinue | Where-Object {{ (($_.Actions | ForEach-Object {{ $_.Execute }) -join ' ').ToLower().Contains('{app}'.ToLower()) } | Unregister-ScheduledTask -Confirm:$false"""; Flags: runhidden; RunOnceId: "TogliPianificazioni"
