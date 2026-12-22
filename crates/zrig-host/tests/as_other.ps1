# Runs a command as the local user ZRIG_OTHER_USER with the password in
# ZRIG_OTHER_PASSWORD, and passes on its output and exit code. For CI only.
$ErrorActionPreference = 'Stop'
$start = [Diagnostics.ProcessStartInfo]::new($args[0])
foreach ($argument in $args[1..($args.Count - 1)]) { $start.ArgumentList.Add($argument) }
$start.UserName = $env:ZRIG_OTHER_USER
$start.Domain = $env:COMPUTERNAME
$start.Password = ConvertTo-SecureString $env:ZRIG_OTHER_PASSWORD -AsPlainText -Force
$start.WorkingDirectory = (Get-Location).Path
$start.UseShellExecute = $false
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
$process = [Diagnostics.Process]::Start($start)
$output = $process.StandardOutput.ReadToEndAsync()
$errors = $process.StandardError.ReadToEndAsync()
if (-not $process.WaitForExit(60000)) {
    $process.Kill()
    [Console]::Error.WriteLine('the command took more than a minute')
    exit 124
}
$process.WaitForExit()
[Console]::Out.Write($output.Result)
[Console]::Error.Write($errors.Result)
exit $process.ExitCode
