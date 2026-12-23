# Parse-only PowerShell syntax check. It never runs what it receives:
# Parser.ParseInput builds a syntax tree and nothing else.
# It listens on a local socket. One request per connection:
# [{ "id": 1, "code": "..." }] then end of stream; the answer is { "errors": [{ id, line, message }] }.
$ErrorActionPreference = 'Stop'
$limit = 4MB
$path = '/run/syntax/parser.sock'

# Report whether this container can reach the internet; it should not.
$client = [System.Net.Sockets.TcpClient]::new()
try { $egress = $client.ConnectAsync('1.1.1.1', 443).Wait(3000) -and $client.Connected }
catch { $egress = $false }
finally { $client.Dispose() }

[System.IO.File]::Delete($path)
$listener = [System.Net.Sockets.Socket]::new('Unix', 'Stream', 'Unspecified')
$listener.Bind([System.Net.Sockets.UnixDomainSocketEndPoint]::new($path))
# The application runs as another user; only it shares this volume.
[System.IO.File]::SetUnixFileMode($path, [System.IO.UnixFileMode]'UserRead,UserWrite,GroupRead,GroupWrite,OtherRead,OtherWrite')
$listener.Listen(16)
Write-Output ('{"level":"INFO","message":"syntax check listening","egress":' + "$egress".ToLower() + '}')

while ($true) {
    $connection = $listener.Accept()
    try {
        $connection.ReceiveTimeout = 10000
        $connection.SendTimeout = 10000
        $buffer = [System.IO.MemoryStream]::new()
        $chunk = [byte[]]::new(65536)
        while (($read = $connection.Receive($chunk)) -gt 0) {
            $buffer.Write($chunk, 0, $read)
            if ($buffer.Length -gt $limit) { throw 'request too large' }
        }
        $items = [System.Text.Encoding]::UTF8.GetString($buffer.ToArray()) | ConvertFrom-Json
        $found = @(foreach ($item in @($items)) {
                # A "using module" statement would make the parser load that module.
                $code = [regex]::Replace([string]$item.code, '(?im)^[ \t]*using[ \t`]+(module|assembly)\b', '# using $1')
                $tokens = $null
                $errors = $null
                [void][System.Management.Automation.Language.Parser]::ParseInput($code, [ref]$tokens, [ref]$errors)
                foreach ($e in @($errors)) {
                    if ($e) { [pscustomobject]@{ id = [long]$item.id; line = [int]$e.Extent.StartLineNumber; message = [string]$e.Message } }
                }
            })
        $json = ConvertTo-Json -InputObject @{ errors = $found } -Compress -Depth 4
        [void]$connection.Send([System.Text.Encoding]::UTF8.GetBytes($json))
    }
    catch {
        Write-Output '{"level":"WARN","message":"a syntax check request failed"}'
    }
    finally {
        $connection.Dispose()
    }
}
