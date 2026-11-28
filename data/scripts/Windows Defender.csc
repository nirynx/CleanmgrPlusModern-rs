[Info]
Title=Windows Defender
Description=Cleans non-critical Microsoft Defender scan history and diagnostic logs without touching active quarantine or real-time protection databases.
RequiresAdmin=1
Risk=Safe

[Files]
File1=DeleteFile|%ProgramData%\Microsoft\Windows Defender\Network Inspection System\Support\*.log
File2=DeleteDir|%ProgramData%\Microsoft\Windows Defender\Scans\History\CacheManager
File3=DeleteDir|%ProgramData%\Microsoft\Windows Defender\Scans\History\ReportLatency\Latency
File4=DeleteFile|%ProgramData%\Microsoft\Windows Defender\Scans\History\Service\*.log
File5=DeleteDir|%ProgramData%\Microsoft\Windows Defender\Scans\MetaStore
File6=DeleteDir|%ProgramData%\Microsoft\Windows Defender\Scans\History\Results\Quick
File7=DeleteDir|%ProgramData%\Microsoft\Windows Defender\Scans\History\Results\Resource
File8=DeleteDir|%ProgramData%\Microsoft\Windows Defender\Support
