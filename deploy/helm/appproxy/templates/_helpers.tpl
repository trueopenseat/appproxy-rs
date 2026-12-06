{{/* The name of the chart. */}}
{{- define "appproxy.name" -}}
{{- default .Chart.Name .Values.nameOverride | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{/* The name of the release, and of what it creates. */}}
{{- define "appproxy.fullname" -}}
{{- if .Values.fullnameOverride -}}
{{- .Values.fullnameOverride | trunc 63 | trimSuffix "-" -}}
{{- else -}}
{{- $name := default .Chart.Name .Values.nameOverride -}}
{{- if contains $name .Release.Name -}}
{{- .Release.Name | trunc 63 | trimSuffix "-" -}}
{{- else -}}
{{- printf "%s-%s" .Release.Name $name | trunc 63 | trimSuffix "-" -}}
{{- end -}}
{{- end -}}
{{- end -}}

{{- define "appproxy.chart" -}}
{{- printf "%s-%s" .Chart.Name .Chart.Version | replace "+" "_" | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{- define "appproxy.labels" -}}
helm.sh/chart: {{ include "appproxy.chart" . }}
{{ include "appproxy.selectorLabels" . }}
{{- if .Chart.AppVersion }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
{{- end }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
{{- end -}}

{{- define "appproxy.selectorLabels" -}}
app.kubernetes.io/name: {{ include "appproxy.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end -}}

{{- define "appproxy.serviceAccountName" -}}
{{- if .Values.serviceAccount.create -}}
{{- default (include "appproxy.fullname" .) .Values.serviceAccount.name -}}
{{- else -}}
{{- default "default" .Values.serviceAccount.name -}}
{{- end -}}
{{- end -}}

{{/* What values.yaml must not ask for. */}}
{{- define "appproxy.validate" -}}
{{- if and .Values.users .Values.oidc -}}
{{- fail "users and oidc cannot both be set: a server signs in one way or the other" -}}
{{- end -}}
{{- end -}}

{{/* The Secret that holds the configuration file. */}}
{{- define "appproxy.secretName" -}}
{{- default (printf "%s-config" (include "appproxy.fullname" .)) .Values.existingSecret -}}
{{- end -}}

{{/*
The configuration file: what values.yaml holds, with the users, the provider
and the store of a persistent installation written into it.
*/}}
{{- define "appproxy.config" -}}
{{- $config := deepCopy (.Values.config | default dict) -}}
{{- $proxy := $config.proxy | default dict -}}
{{- if .Values.users -}}
{{- $_ := set $proxy "users" .Values.users -}}
{{- end -}}
{{- if .Values.oidc -}}
{{- $_ := set $proxy "oidc" .Values.oidc -}}
{{- end -}}
{{- if .Values.persistence.enabled -}}
{{- $_ := set $proxy "store" "sqlite" -}}
{{- $_ := set $proxy "store-path" (printf "%s/appproxy.db" .Values.persistence.mountPath) -}}
{{- end -}}
{{- $_ := set $config "proxy" $proxy -}}
{{ toYaml $config }}
{{- end -}}
