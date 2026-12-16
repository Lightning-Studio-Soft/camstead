variable "env" {
  description = "dev or prod: the host is ftps-<env>.<domain> (prod: ftps.<domain>), its token SSM /camstead/<env>/ftps."
  type        = string

  validation {
    condition     = contains(["dev", "prod"], var.env)
    error_message = "env is dev or prod."
  }
}

variable "cloud_url" {
  description = "The environment's API (CLOUD_URL): the server checks every camera login there."
  type        = string

  validation {
    condition     = startswith(var.cloud_url, "https://")
    error_message = "cloud_url is an https:// URL."
  }
}

variable "ssh_public_key" {
  description = "The public half of private/aws/ftps/<env>-ssh (make ftps-ssh-key): the only key the host's ubuntu user accepts."
  type        = string

  validation {
    condition     = startswith(var.ssh_public_key, "ssh-ed25519 ") || startswith(var.ssh_public_key, "ssh-rsa ")
    error_message = "ssh_public_key is an OpenSSH public key line."
  }
}

variable "ssh_cidrs" {
  description = "Who may reach port 22: the public IPv4 of the machine that runs make (read at plan time, FTPS_SSH_FROM overrides it). Never the whole internet."
  type        = list(string)

  validation {
    condition     = length(var.ssh_cidrs) > 0 && alltrue([for c in var.ssh_cidrs : can(cidrhost(c, 0)) && tonumber(split("/", c)[1]) >= 24])
    error_message = "ssh_cidrs are IPv4 CIDRs no wider than a /24."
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
  type    = string
  default = "us-east-1a"
}

variable "bundle_id" {
  description = "The Lightsail plan (aws lightsail get-bundles). nano_3_0: 2 vCPUs, 512 MB, 20 GB, 1 TB of transfer a month, one public IPv4, $5 a month (2026-10-14). With 1 GB of swap it holds a few whole uploads at once (each is read into memory, up to 200 MB)."
  type        = string
  default     = "nano_3_0"
}

variable "blueprint_id" {
  description = "Ubuntu 24.04 LTS (x86_64: Lightsail has no arm64 plans); certbot is in its archive."
  type        = string
  default     = "ubuntu_24_04"
}

variable "swap_mb" {
  type    = number
  default = 1024
}

variable "passive_ports" {
  description = "Passive data connections (one per upload in progress): FTPS_PASSIVE_PORTS and the firewall."
  type        = object({ from = number, to = number })
  default     = { from = 50000, to = 50199 }
}
