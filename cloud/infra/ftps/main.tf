# The FTPS ingest for cameras without a hub (ADR 0034, contracts/recording.md
# → "Cameras without a hub: FTPS"): camstead-ftps (hub/crates/camstead-ftps)
# on one small arm64 instance per environment, at ftps[-<env>].mycamstead.com.
#
# - On demand (2026-10-24, ondemand.py): stopped until someone starts it
#   (make ftps-start), powered off after idle_stop_minutes without an upload.
#   No Elastic IP: each boot puts its own public IPv4 in the passive replies
#   (cameras use PASV only) and the A record, and a shutdown parks the record
#   at 192.0.2.1, so a stopped host costs only its disk. Cameras are given
#   the name, never the address.
# - A Let's Encrypt certificate (RSA: the cameras offer ECDHE-RSA), renewed
#   by certbot's timer over HTTP-01 on port 80.
# - No SSH: administration goes through SSM Run Command (infra/ftps/on_host.sh).
# - No bucket key: every camera login is checked with the cloud, which
#   answers 1-hour R2 credentials for that camera's prefix only. The host
#   reads its token (SSM) and its binary (the artifact bucket), nothing else.
#
# setup.sh.tftpl runs once, at the first boot, and a change to it doesn't
# touch a host that exists (ignore_changes below): bring ondemand.py to one
# with make ftps-ondemand, or replace it on purpose with -replace.

locals {
  name          = "camstead-ftps-${var.env}"
  hostname      = var.env == "prod" ? "ftps.${var.domain}" : "ftps-${var.env}.${var.domain}"
  ssm_parameter = "/camstead/${var.env}/ftps"
  binary_key    = "ftps/${var.env}/camstead-ftps"
  # TEST-NET-1 (RFC 5737): where a stopped host's name points (ondemand.py).
  parked_ip    = "192.0.2.1"
  idle_minutes = var.env == "prod" ? 0 : var.idle_stop_minutes
}

provider "aws" {
  region = var.region

  default_tags {
    tags = {
      Project     = "camstead"
      ManagedBy   = "terraform"
      Module      = "cloud/infra/ftps"
      Environment = var.env
    }
  }
}

data "aws_caller_identity" "current" {}

data "aws_route53_zone" "main" {
  name = var.domain
}

# Canonical's current Ubuntu 24.04 LTS for arm64 (its SSM agent is
# preinstalled; certbot is in its archive).
data "aws_ssm_parameter" "ubuntu" {
  name = "/aws/service/canonical/ubuntu/server/24.04/stable/current/arm64/hvm/ebs-gp3/ami-id"
}

data "aws_vpc" "default" {
  default = true
}

data "aws_subnet" "main" {
  vpc_id            = data.aws_vpc.default.id
  availability_zone = var.availability_zone
  default_for_az    = true
}

# ------------------------------------------------------------------ network

resource "aws_security_group" "ftps" {
  name        = local.name
  description = "camstead-ftps: FTP control, passive data, ACME HTTP-01 (no SSH)"
  vpc_id      = data.aws_vpc.default.id

  tags = {
    Name = local.name
  }
}

resource "aws_vpc_security_group_ingress_rule" "control" {
  security_group_id = aws_security_group.ftps.id
  description       = "FTP control (explicit TLS is required)"
  ip_protocol       = "tcp"
  from_port         = 21
  to_port           = 21
  cidr_ipv4         = "0.0.0.0/0"
}

resource "aws_vpc_security_group_ingress_rule" "passive" {
  security_group_id = aws_security_group.ftps.id
  description       = "FTP passive data"
  ip_protocol       = "tcp"
  from_port         = var.passive_ports.from
  to_port           = var.passive_ports.to
  cidr_ipv4         = "0.0.0.0/0"
}

resource "aws_vpc_security_group_ingress_rule" "acme" {
  security_group_id = aws_security_group.ftps.id
  description       = "ACME HTTP-01 for the certificate (certbot standalone, only while it runs)"
  ip_protocol       = "tcp"
  from_port         = 80
  to_port           = 80
  cidr_ipv4         = "0.0.0.0/0"
}

# Packages, Let's Encrypt, SSM, the cloud's API and R2.
resource "aws_vpc_security_group_egress_rule" "all" {
  security_group_id = aws_security_group.ftps.id
  ip_protocol       = "-1"
  cidr_ipv4         = "0.0.0.0/0"
}

# The host owns the address: it sets it at every boot (before certbot, the
# first time) and parks it at shutdown. The TTL is ondemand.py's and
# power.sh's, which delete the record by its exact value.
resource "aws_route53_record" "ftps" {
  zone_id = data.aws_route53_zone.main.zone_id
  name    = local.hostname
  type    = "A"
  ttl     = 60
  records = [local.parked_ip]

  lifecycle {
    ignore_changes = [records]
  }
}

# --------------------------------------------------------------------- role

data "aws_iam_policy_document" "assume" {
  statement {
    actions = ["sts:AssumeRole"]
    principals {
      type        = "Service"
      identifiers = ["ec2.amazonaws.com"]
    }
  }
}

resource "aws_iam_role" "ftps" {
  name               = local.name
  description        = "camstead-ftps host: its token, its binary, its A record, SSM Run Command"
  assume_role_policy = data.aws_iam_policy_document.assume.json
}

# Run Command and Session Manager. This managed policy also allows
# ssm:GetParameter(s) on every parameter; the deny below takes that back.
resource "aws_iam_role_policy_attachment" "ssm_core" {
  role       = aws_iam_role.ftps.name
  policy_arn = "arn:aws:iam::aws:policy/AmazonSSMManagedInstanceCore"
}

locals {
  parameter_arn = "arn:aws:ssm:${var.region}:${data.aws_caller_identity.current.account_id}:parameter${local.ssm_parameter}"
}

data "aws_iam_policy_document" "ftps" {
  statement {
    sid       = "Token"
    actions   = ["ssm:GetParameter"]
    resources = [local.parameter_arn]
  }

  # A host on the internet never reads the account's other secrets (the R2
  # key, signing keys, other products').
  statement {
    sid    = "NoOtherParameters"
    effect = "Deny"
    actions = [
      "ssm:GetParameter",
      "ssm:GetParameters",
      "ssm:GetParametersByPath",
      "ssm:GetParameterHistory",
    ]
    not_resources = [local.parameter_arn]
  }

  statement {
    sid       = "Binary"
    actions   = ["s3:GetObject"]
    resources = ["arn:aws:s3:::${var.artifact_bucket}/ftps/${var.env}/*"]
  }

  # Its own A record only (ondemand.py: set at boot, parked at shutdown).
  statement {
    sid       = "OwnRecord"
    actions   = ["route53:ChangeResourceRecordSets"]
    resources = [data.aws_route53_zone.main.arn]

    condition {
      test     = "ForAllValues:StringEquals"
      variable = "route53:ChangeResourceRecordSetsNormalizedRecordNames"
      values   = [local.hostname]
    }
    condition {
      test     = "ForAllValues:StringEquals"
      variable = "route53:ChangeResourceRecordSetsRecordTypes"
      values   = ["A"]
    }
    condition {
      test     = "ForAllValues:StringEquals"
      variable = "route53:ChangeResourceRecordSetsActions"
      values   = ["UPSERT", "DELETE", "CREATE"]
    }
  }

  statement {
    sid       = "RecordChangeStatus"
    actions   = ["route53:GetChange"]
    resources = ["arn:aws:route53:::change/*"]
  }
}

resource "aws_iam_role_policy" "ftps" {
  name   = "token-and-binary"
  role   = aws_iam_role.ftps.id
  policy = data.aws_iam_policy_document.ftps.json
}

resource "aws_iam_instance_profile" "ftps" {
  name = local.name
  role = aws_iam_role.ftps.name
}

# ----------------------------------------------------------------- instance

resource "aws_instance" "ftps" {
  ami                    = data.aws_ssm_parameter.ubuntu.insecure_value
  instance_type          = var.instance_type
  subnet_id              = data.aws_subnet.main.id
  vpc_security_group_ids = [aws_security_group.ftps.id]
  iam_instance_profile   = aws_iam_instance_profile.ftps.name
  # A new public IPv4 at every start, released at every stop.
  associate_public_ip_address = true
  # Powering off (idle, or make ftps-stop) stops it; never terminates it.
  instance_initiated_shutdown_behavior = "stop"

  # Gzipped (cloud-init unpacks it): with ondemand.py it passes EC2's 16 KB.
  user_data_base64 = base64gzip(templatefile("${path.module}/setup.sh.tftpl", {
    hostname        = local.hostname
    zone_id         = data.aws_route53_zone.main.zone_id
    idle_minutes    = local.idle_minutes
    cloud_url       = var.cloud_url
    region          = var.region
    ssm_parameter   = local.ssm_parameter
    artifact_bucket = var.artifact_bucket
    binary_key      = local.binary_key
    passive_from    = var.passive_ports.from
    passive_to      = var.passive_ports.to
    swap_mb         = var.swap_mb
    fetch_py        = file("${path.module}/fetch.py")
    ondemand_py     = file("${path.module}/ondemand.py")
  }))
  user_data_replace_on_change = true

  # Throttled at the baseline rather than billed for surplus CPU (a flood
  # of TLS handshakes would otherwise cost money).
  credit_specification {
    cpu_credits = "standard"
  }

  metadata_options {
    http_endpoint               = "enabled"
    http_tokens                 = "required"
    http_put_response_hop_limit = 1
  }

  root_block_device {
    volume_type = "gp3"
    volume_size = var.volume_gb
    encrypted   = true
  }

  tags = {
    Name = local.name
  }

  lifecycle {
    # A new Ubuntu image or setup script doesn't replace a host that exists
    # (unattended-upgrades patches it; make ftps-ondemand updates
    # ondemand.py); replace it on purpose with -replace. user_data: the
    # first hosts' setup, from before it was gzipped (2026-10-24).
    # associate_public_ip_address reads back false while the host is
    # stopped (no address then), and it forces a replacement: a plan on a
    # stopped host would destroy it.
    ignore_changes = [ami, user_data, user_data_base64, associate_public_ip_address]
  }

  # certbot runs at the first boot: the name, port 80 and the role first.
  depends_on = [aws_route53_record.ftps, aws_vpc_security_group_ingress_rule.acme, aws_iam_role_policy.ftps]
}
