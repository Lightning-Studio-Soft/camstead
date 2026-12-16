variable "env" {
  description = "dev or prod: the host is ftps-<env>.<domain> (prod: ftps.<domain>), its token SSM /camstead/<env>/ftps."
  type        = string

  validation {
    condition     = contains(["dev", "prod"], var.env)
    error_message = "env is dev or prod."
  }
}

variable "artifact_bucket" {
  description = "camstead-artifacts-<account>-<region> (from the Makefile, so the account id stays out of git): the host reads its binary from ftps/<env>/ there."
  type        = string
}

variable "cloud_url" {
  description = "The environment's API (CLOUD_URL): the server checks every camera login there."
  type        = string

  validation {
    condition     = startswith(var.cloud_url, "https://")
    error_message = "cloud_url is an https:// URL."
  }
}

variable "domain" {
  description = "The zone (cloud/infra/dns) the host's A record goes in."
  type        = string
  default     = "mycamstead.com"
}

variable "region" {
  type    = string
  default = "us-east-1"
}

variable "availability_zone" {
  description = "Where the instance runs (the default VPC's subnet there)."
  type        = string
  default     = "us-east-1a"
}

variable "instance_type" {
  description = "arm64 (Graviton). 512 MB with 1 GB of swap holds a few whole uploads at once (each is read into memory, up to 200 MB)."
  type        = string
  default     = "t4g.nano"
}

variable "idle_stop_minutes" {
  description = "On demand (ondemand.py): the host powers off, and the instance stops, after this many minutes without an upload; 0 keeps it on. prod on EC2 is always kept on."
  type        = number
  default     = 60

  validation {
    condition     = var.idle_stop_minutes >= 0
    error_message = "idle_stop_minutes is 0 (always on) or more."
  }
}

variable "volume_gb" {
  type    = number
  default = 8
}

variable "swap_mb" {
  type    = number
  default = 1024
}

variable "passive_ports" {
  description = "Passive data connections (one per upload in progress): FTPS_PASSIVE_PORTS and the security group."
  type        = object({ from = number, to = number })
  default     = { from = 50000, to = 50199 }
}
