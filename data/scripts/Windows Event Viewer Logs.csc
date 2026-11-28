[Info]
Title=Windows Event Viewer Logs
Description=Clears all Windows Event Viewer log channels using wevtutil.exe. Useful for troubleshooting or reclaiming log space.
Warning=Clearing Event Viewer logs removes diagnostic audit history.
Confirm=1
RequiresAdmin=1
Risk=Caution

[Files]
File1=Detect|HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Services\EventLog
File2=Calc|%SystemRoot%\System32\Winevt\Logs
Task1=Exec|for /F "tokens=*" %1 in ('wevtutil.exe el') DO wevtutil.exe cl "%1"
