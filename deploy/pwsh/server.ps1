# Parse-only PowerShell syntax check. It never runs what it receives:
# Parser.ParseInput builds a syntax tree and nothing else.
# POST / with [{ "id": 1, "code": "..." }] returns { "errors": [{ id, line, message }] }.
$ErrorActionPreference = 'Stop'
$limit = 4MB
$listener = [System.Net.HttpListener]::new()
$listener.Prefixes.Add('http://*:8090/')
$listener.Start()
# Report whether this container can reach the internet; it should not.
$client = [System.Net.Sockets.TcpClient]::new()
try { $egress = $client.ConnectAsync('1.1.1.1', 443).Wait(3000) -and $client.Connected }
catch { $egress = $false }
finally { $client.Dispose() }
Write-Output ('{"level":"INFO","message":"syntax check listening","egress":' + "$egress".ToLower() + '}')
while ($listener.IsListening) {
    $context = $listener.GetContext()
    $response = $context.Response
    try {
        $request = $context.Request
        if ($request.HttpMethod -eq 'GET') {
            $json = '{"status":"ok"}'
        }
        elseif ($request.HttpMethod -ne 'POST' -or $request.ContentLength64 -lt 0 -or $request.ContentLength64 -gt $limit) {
            $response.StatusCode = 400
            $json = '{"failure":"bad request"}'
        }
        else {
            $reader = [System.IO.StreamReader]::new($request.InputStream, [System.Text.Encoding]::UTF8)
            $items = $reader.ReadToEnd() | ConvertFrom-Json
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
        }
    }
    catch {
        $response.StatusCode = 500
        $json = '{"failure":"the syntax check failed"}'
    }
    try {
        $bytes = [System.Text.Encoding]::UTF8.GetBytes($json)
        $response.ContentType = 'application/json'
        $response.ContentLength64 = $bytes.Length
        $response.OutputStream.Write($bytes, 0, $bytes.Length)
        $response.Close()
    }
    catch {
        Write-Output '{"level":"WARN","message":"client went away"}'
    }
}
