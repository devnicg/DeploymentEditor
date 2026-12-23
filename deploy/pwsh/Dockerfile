FROM mcr.microsoft.com/powershell:lts-alpine-3.20
RUN adduser -D -u 10001 checker && mkdir -p /run/syntax && chown checker /run/syntax
COPY deploy/pwsh/server.ps1 /app/server.ps1
USER checker
ENV POWERSHELL_TELEMETRY_OPTOUT=1 HOME=/tmp
CMD ["pwsh", "-NoLogo", "-NoProfile", "-NonInteractive", "-File", "/app/server.ps1"]
