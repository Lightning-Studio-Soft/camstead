# The FTPS ingest for cameras without a hub (ADR 0034) on Lightsail, for
# prod: the same camstead-ftps service as infra/ftps (dev's EC2), on a plan
# whose price includes 1 TB of transfer a month. On EC2 every uploaded byte
# leaves AWS again for R2 at $0.09/GB; here it counts against the allowance
# (both directions do), and only data out beyond it is billed.
#
# - A static IP, which passive replies name (cameras use PASV only).
# - A Let's Encrypt certificate (RSA: the cameras offer ECDHE-RSA), renewed
#   by certbot's timer over HTTP-01 on port 80.
# - No AWS credentials on the box: Lightsail has no instance role, and the
#   host needs none. The first boot (setup.sh.tftpl) prepares everything but
#   the token and the binary; infra/ftps-lightsail/deploy.sh (make
#   ftps-deploy) brings both over SSH, then and for every update. So the
#   token is never in user data (which any process on the box could read
#   from the metadata service) or in Terraform's state.
# - SSH: one key (private/aws/ftps/<env>-ssh, made here, never uploaded),
#   from var.ssh_cidrs only.
#
# setup.sh.tftpl runs once, at the first boot; changing it (or a variable it
# uses) replaces the instance, keeping the IP and the name. A new instance
# has new SSH host keys: deploy.sh then pins them again.

locals {
  # Lightsail names are unique across its resource types (a key pair and a
  # static IP can't share one): the static IP is <name>-ip, the key <name>-key.
  name     = "camstead-ftps-${var.env}"
  hostname = var.env == "prod" ? "ftps.${var.domain}" : "ftps-${var.env}.${var.domain}"
  tags = {
    Project     = "camstead"
    ManagedBy   = "terraform"
    Module      = "cloud/infra/ftps-lightsail"
    Environment = var.env
  }
}

provider "aws" {
  region = var.region
}

data "aws_route53_zone" "main" {
  name = var.domain
}

# ------------------------------------------------------------------ network

resource "aws_lightsail_static_ip" "ftps" {
  name = "${local.name}-ip"
}

# Made before the instance, so the name already resolves when certbot asks.
resource "aws_route53_record" "ftps" {
  zone_id = data.aws_route53_zone.main.zone_id
  name    = local.hostname
  type    = "A"
  ttl     = 300
  records = [aws_lightsail_static_ip.ftps.ip_address]
}

resource "aws_lightsail_key_pair" "ftps" {
  name       = "${local.name}-key"
  public_key = var.ssh_public_key
  tags       = local.tags
}

# ----------------------------------------------------------------- instance

resource "aws_lightsail_instance" "ftps" {
  name              = local.name
  availability_zone = var.availability_zone
  blueprint_id      = var.blueprint_id
  bundle_id         = var.bundle_id
  key_pair_name     = aws_lightsail_key_pair.ftps.name
  # Cameras, Let's Encrypt, the cloud and R2 all speak IPv4; no second
  # address family to firewall.
  ip_address_type = "ipv4"

  user_data = templatefile("${path.module}/setup.sh.tftpl", {
    hostname     = local.hostname
    public_ip    = aws_lightsail_static_ip.ftps.ip_address
    cloud_url    = var.cloud_url
    passive_from = var.passive_ports.from
    passive_to   = var.passive_ports.to
    swap_mb      = var.swap_mb
    install_sh   = file("${path.module}/install.sh")
  })

  tags = local.tags

  # certbot runs at the first boot: the name first.
  depends_on = [aws_route53_record.ftps]
}

resource "aws_lightsail_static_ip_attachment" "ftps" {
  static_ip_name = aws_lightsail_static_ip.ftps.name
  instance_name  = aws_lightsail_instance.ftps.name
}

# The whole firewall (a new instance opens 22 and 80 to everyone; this
# replaces that set): FTP control, passive data, ACME HTTP-01, and SSH from
# var.ssh_cidrs alone (not even Lightsail's browser SSH).
resource "aws_lightsail_instance_public_ports" "ftps" {
  instance_name = aws_lightsail_instance.ftps.name

  port_info {
    protocol  = "tcp"
    from_port = 21
    to_port   = 21
    cidrs     = ["0.0.0.0/0"]
  }

  port_info {
    protocol  = "tcp"
    from_port = var.passive_ports.from
    to_port   = var.passive_ports.to
    cidrs     = ["0.0.0.0/0"]
  }

  port_info {
    protocol  = "tcp"
    from_port = 80
    to_port   = 80
    cidrs     = ["0.0.0.0/0"]
  }

  port_info {
    protocol  = "tcp"
    from_port = 22
    to_port   = 22
    cidrs     = var.ssh_cidrs
  }
}
