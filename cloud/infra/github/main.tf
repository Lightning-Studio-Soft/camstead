# GitHub Actions deploys the cloud without stored AWS keys: the workflows
# in .github/workflows sign in through GitHub's OIDC provider and take one
# role per GitHub environment (dev: every merge to main; prod: the release
# workflow). Each environment allows main only (tools/setup_github_repo.sh),
# and each role trusts its environment's subject only.
#
# A role reaches its own environment's camstead-cloud-<env> stack and what
# that stack owns, by name: functions, tables, log groups, roles, schedules,
# its two APIs (looked up by name, so no ids live in git), its custom domains
# and their DNS records. Prod's also uploads the website's downloads/ and
# adds the support@ mail rule. Nothing reaches the other products in the
# account.

provider "aws" {
  region = var.region

  default_tags {
    tags = {
      Project   = "camstead"
      ManagedBy = "terraform"
      Module    = "cloud/infra/github"
    }
  }
}

data "aws_caller_identity" "current" {}
data "aws_partition" "current" {}

locals {
  account   = data.aws_caller_identity.current.account_id
  partition = data.aws_partition.current.partition
  region    = var.region
  artifacts = "camstead-artifacts-${local.account}-${var.region}"
}

data "aws_route53_zone" "main" {
  name = var.domain
}

# The website's bucket and distribution (infra/site), for prod's downloads.
data "terraform_remote_state" "site" {
  backend = "s3"
  config = {
    bucket = local.artifacts
    key    = "terraform/site.tfstate"
    region = var.region
  }
}

# GitHub's OIDC provider, once for the account. AWS checks GitHub's
# certificate against its own trusted roots, so no thumbprint is pinned.
resource "aws_iam_openid_connect_provider" "github" {
  url            = "https://token.actions.githubusercontent.com"
  client_id_list = ["sts.amazonaws.com"]
}

# Each stack's two APIs (SAM names the HTTP API after the stack).
data "aws_apigatewayv2_apis" "http" {
  for_each      = var.environments
  name          = "camstead-cloud-${each.key}"
  protocol_type = "HTTP"
}

data "aws_apigatewayv2_apis" "ws" {
  for_each      = var.environments
  name          = "camstead-rendezvous-${each.key}"
  protocol_type = "WEBSOCKET"
}

data "aws_iam_policy_document" "trust" {
  for_each = var.environments

  statement {
    actions = ["sts:AssumeRoleWithWebIdentity"]
    principals {
      type        = "Federated"
      identifiers = [aws_iam_openid_connect_provider.github.arn]
    }
    condition {
      test     = "StringEquals"
      variable = "token.actions.githubusercontent.com:aud"
      values   = ["sts.amazonaws.com"]
    }
    condition {
      test     = "StringEquals"
      variable = "token.actions.githubusercontent.com:sub"
      values   = ["${var.oidc_subject_prefix}:environment:${each.key}"]
    }
  }
}

resource "aws_iam_role" "deploy" {
  for_each             = var.environments
  name                 = "camstead-github-deploy-${each.key}"
  description          = "GitHub Actions (environment ${each.key}) deploys camstead-cloud-${each.key}"
  assume_role_policy   = data.aws_iam_policy_document.trust[each.key].json
  max_session_duration = 3600
}

# The most any of a stack's functions may do, whatever their own policies
# say: this environment's tables, parameters, logs, functions and sockets,
# email from the product's domain, and prod's inbound mail. A right that
# cloud/template.yaml gives a function must be here too
# (`make github-check` tries them).
data "aws_iam_policy_document" "function_boundary" {
  for_each = var.environments

  statement {
    sid = "Tables"
    actions = [
      "dynamodb:BatchGetItem",
      "dynamodb:BatchWriteItem",
      "dynamodb:ConditionCheckItem",
      "dynamodb:DeleteItem",
      "dynamodb:DescribeTable",
      "dynamodb:GetItem",
      "dynamodb:PutItem",
      "dynamodb:Query",
      "dynamodb:Scan",
      "dynamodb:UpdateItem",
    ]
    resources = [
      "arn:${local.partition}:dynamodb:${local.region}:${local.account}:table/camstead-*-${each.key}",
      "arn:${local.partition}:dynamodb:${local.region}:${local.account}:table/camstead-*-${each.key}/index/*",
    ]
  }
  statement {
    sid     = "Parameters"
    actions = ["ssm:GetParameter", "ssm:GetParameters", "ssm:GetParametersByPath"]
    resources = concat(
      ["arn:${local.partition}:ssm:${local.region}:${local.account}:parameter/camstead/${each.key}/*"],
      [for p in each.value.shared_parameters : "arn:${local.partition}:ssm:${local.region}:${local.account}:parameter${p}"],
    )
  }
  statement {
    sid       = "ParametersDecrypt"
    actions   = ["kms:Decrypt"]
    resources = ["*"]
    condition {
      test     = "StringEquals"
      variable = "kms:ViaService"
      values   = ["ssm.${local.region}.amazonaws.com"]
    }
  }
  statement {
    sid       = "Logs"
    actions   = ["logs:CreateLogGroup", "logs:CreateLogStream", "logs:PutLogEvents"]
    resources = ["arn:${local.partition}:logs:${local.region}:${local.account}:log-group:/aws/lambda/camstead-*-${each.key}:*"]
  }
  statement {
    sid       = "Functions"
    actions   = ["lambda:InvokeFunction"]
    resources = [
      "arn:${local.partition}:lambda:${local.region}:${local.account}:function:camstead-*-${each.key}",
      "arn:${local.partition}:lambda:${local.region}:${local.account}:function:camstead-*-${each.key}:*",
    ]
  }
  # The product's domain (dev keeps the template's placeholder).
  statement {
    sid     = "Email"
    actions = ["ses:SendEmail", "ses:SendRawEmail"]
    resources = [
      "arn:${local.partition}:ses:${local.region}:${local.account}:identity/${var.domain}",
      "arn:${local.partition}:ses:${local.region}:${local.account}:identity/camstead.example",
    ]
  }
  # API ids are random: any API of the account, but only to answer sockets.
  statement {
    sid       = "Sockets"
    actions   = ["execute-api:ManageConnections"]
    resources = ["arn:${local.partition}:execute-api:${local.region}:${local.account}:*/v1/*/@connections/*"]
  }
  dynamic "statement" {
    for_each = each.value.inbound_mail ? [1] : []
    content {
      sid       = "InboundMail"
      actions   = ["s3:GetObject"]
      resources = ["arn:${local.partition}:s3:::camstead-inbound-mail-${local.account}/*"]
    }
  }
}

resource "aws_iam_policy" "function_boundary" {
  for_each    = var.environments
  name        = "camstead-function-boundary-${each.key}"
  description = "The most a camstead-cloud-${each.key} function may do"
  policy      = data.aws_iam_policy_document.function_boundary[each.key].json
}

data "aws_iam_policy_document" "deploy" {
  for_each = var.environments

  # The stack, and SAM's transform.
  statement {
    sid = "Stack"
    actions = [
      "cloudformation:CreateChangeSet",
      "cloudformation:DeleteChangeSet",
      "cloudformation:DescribeChangeSet",
      "cloudformation:ExecuteChangeSet",
      "cloudformation:DescribeStacks",
      "cloudformation:DescribeStackEvents",
      "cloudformation:DescribeStackResource",
      "cloudformation:DescribeStackResources",
      "cloudformation:GetTemplate",
      "cloudformation:ListStackResources",
    ]
    resources = ["arn:${local.partition}:cloudformation:${local.region}:${local.account}:stack/camstead-cloud-${each.key}/*"]
  }
  statement {
    sid       = "SamTransform"
    actions   = ["cloudformation:CreateChangeSet"]
    resources = ["arn:${local.partition}:cloudformation:${local.region}:aws:transform/Serverless-2016-10-31"]
  }
  statement {
    sid       = "TemplateChecks"
    actions   = ["cloudformation:ValidateTemplate", "cloudformation:GetTemplateSummary"]
    resources = ["*"]
  }

  # `aws cloudformation package` uploads the Lambda zips here; Lambda reads
  # them with the deployer's rights.
  statement {
    sid       = "ArtifactBucket"
    actions   = ["s3:ListBucket", "s3:GetBucketLocation"]
    resources = ["arn:${local.partition}:s3:::${local.artifacts}"]
  }
  statement {
    sid       = "ArtifactObjects"
    actions   = ["s3:GetObject", "s3:PutObject"]
    resources = ["arn:${local.partition}:s3:::${local.artifacts}/camstead-cloud-${each.key}/*"]
  }

  statement {
    sid     = "Functions"
    actions = ["lambda:*"]
    resources = [
      "arn:${local.partition}:lambda:${local.region}:${local.account}:function:camstead-*-${each.key}",
      "arn:${local.partition}:lambda:${local.region}:${local.account}:function:camstead-*-${each.key}:*",
    ]
  }

  # SAM makes one role per function; it may attach only Lambda's basic
  # logging policy and pass the role only to Lambda. What a role may do is
  # confined by the boundary below: none can be made, or given rights,
  # without it, and it can't be taken off.
  statement {
    sid = "FunctionRolesBounded"
    actions = [
      "iam:CreateRole",
      "iam:PutRolePolicy",
      "iam:PutRolePermissionsBoundary",
    ]
    resources = ["arn:${local.partition}:iam::${local.account}:role/camstead-cloud-${each.key}-*"]
    condition {
      test     = "ArnEquals"
      variable = "iam:PermissionsBoundary"
      values   = ["arn:${local.partition}:iam::${local.account}:policy/camstead-function-boundary-${each.key}"]
    }
  }
  statement {
    sid = "FunctionRoles"
    actions = [
      "iam:DeleteRole",
      "iam:GetRole",
      "iam:UpdateRole",
      "iam:UpdateAssumeRolePolicy",
      "iam:DeleteRolePolicy",
      "iam:GetRolePolicy",
      "iam:ListRolePolicies",
      "iam:ListAttachedRolePolicies",
      "iam:TagRole",
      "iam:UntagRole",
      "iam:ListRoleTags",
    ]
    resources = ["arn:${local.partition}:iam::${local.account}:role/camstead-cloud-${each.key}-*"]
  }
  statement {
    sid       = "FunctionRolesManagedPolicy"
    actions   = ["iam:AttachRolePolicy", "iam:DetachRolePolicy"]
    resources = ["arn:${local.partition}:iam::${local.account}:role/camstead-cloud-${each.key}-*"]
    condition {
      test     = "ArnEquals"
      variable = "iam:PolicyARN"
      values   = ["arn:${local.partition}:iam::aws:policy/service-role/AWSLambdaBasicExecutionRole"]
    }
  }
  statement {
    sid       = "PassFunctionRoles"
    actions   = ["iam:PassRole"]
    resources = ["arn:${local.partition}:iam::${local.account}:role/camstead-cloud-${each.key}-*"]
    condition {
      test     = "StringEquals"
      variable = "iam:PassedToService"
      values   = ["lambda.amazonaws.com"]
    }
  }

  statement {
    sid     = "Tables"
    actions = ["dynamodb:*"]
    resources = [
      "arn:${local.partition}:dynamodb:${local.region}:${local.account}:table/camstead-*-${each.key}",
      "arn:${local.partition}:dynamodb:${local.region}:${local.account}:table/camstead-*-${each.key}/*",
    ]
  }

  statement {
    sid = "LogGroups"
    actions = [
      "logs:CreateLogGroup",
      "logs:DeleteLogGroup",
      "logs:PutRetentionPolicy",
      "logs:DeleteRetentionPolicy",
      "logs:TagResource",
      "logs:UntagResource",
      "logs:TagLogGroup",
      "logs:UntagLogGroup",
      "logs:ListTagsForResource",
      "logs:ListTagsLogGroup",
    ]
    resources = [
      "arn:${local.partition}:logs:${local.region}:${local.account}:log-group:/aws/lambda/camstead-*-${each.key}",
      "arn:${local.partition}:logs:${local.region}:${local.account}:log-group:/aws/lambda/camstead-*-${each.key}:*",
    ]
  }
  statement {
    sid       = "LogGroupsRead"
    actions   = ["logs:DescribeLogGroups"]
    resources = ["*"]
  }

  # The functions' schedules (SAM `Type: Schedule`).
  statement {
    sid = "Schedules"
    actions = [
      "events:PutRule",
      "events:DeleteRule",
      "events:DescribeRule",
      "events:EnableRule",
      "events:DisableRule",
      "events:PutTargets",
      "events:RemoveTargets",
      "events:ListTargetsByRule",
      "events:TagResource",
      "events:UntagResource",
      "events:ListTagsForResource",
    ]
    resources = ["arn:${local.partition}:events:${local.region}:${local.account}:rule/camstead-cloud-${each.key}-*"]
  }

  # The stack's own APIs and custom domains only; listing is account-wide.
  statement {
    sid     = "Apis"
    actions = ["apigateway:GET", "apigateway:POST", "apigateway:PUT", "apigateway:PATCH", "apigateway:DELETE"]
    resources = concat(
      flatten([for id in concat(tolist(data.aws_apigatewayv2_apis.http[each.key].ids), tolist(data.aws_apigatewayv2_apis.ws[each.key].ids)) : [
        "arn:${local.partition}:apigateway:${local.region}::/apis/${id}",
        "arn:${local.partition}:apigateway:${local.region}::/apis/${id}/*",
      ]]),
      flatten([for d in each.value.api_domains : [
        "arn:${local.partition}:apigateway:${local.region}::/domainnames/${d}",
        "arn:${local.partition}:apigateway:${local.region}::/domainnames/${d}/*",
      ]]),
    )
  }
  statement {
    sid     = "ApisListAndTags"
    actions = ["apigateway:GET", "apigateway:PUT", "apigateway:POST", "apigateway:DELETE"]
    resources = [
      "arn:${local.partition}:apigateway:${local.region}::/apis",
      "arn:${local.partition}:apigateway:${local.region}::/domainnames",
      "arn:${local.partition}:apigateway:${local.region}::/tags/*",
    ]
  }
  statement {
    sid       = "Certificates"
    actions   = ["acm:DescribeCertificate", "acm:ListCertificates"]
    resources = ["*"]
  }

  # DNS: only this environment's names and record types in the product's zone.
  statement {
    sid       = "Records"
    actions   = ["route53:ChangeResourceRecordSets"]
    resources = [data.aws_route53_zone.main.arn]
    condition {
      test     = "ForAllValues:StringEquals"
      variable = "route53:ChangeResourceRecordSetsNormalizedRecordNames"
      values   = each.value.record_names
    }
    condition {
      test     = "ForAllValues:StringEquals"
      variable = "route53:ChangeResourceRecordSetsRecordTypes"
      values   = each.value.record_types
    }
  }
  statement {
    sid       = "ZoneRead"
    actions   = ["route53:GetHostedZone", "route53:ListResourceRecordSets"]
    resources = [data.aws_route53_zone.main.arn]
  }
  statement {
    sid       = "DnsRead"
    actions   = ["route53:GetChange", "route53:ListHostedZones", "route53:ListHostedZonesByName"]
    resources = ["*"]
  }

  # `make e2e ENV=dev` reads the synthetic sign-in code (dev only).
  dynamic "statement" {
    for_each = each.value.e2e_parameter ? [1] : []
    content {
      sid       = "E2eCode"
      actions   = ["ssm:GetParameter"]
      resources = ["arn:${local.partition}:ssm:${local.region}:${local.account}:parameter/camstead/${each.key}/e2e/*"]
    }
  }
  dynamic "statement" {
    for_each = each.value.e2e_parameter ? [1] : []
    content {
      sid       = "E2eCodeDecrypt"
      actions   = ["kms:Decrypt"]
      resources = ["*"]
      condition {
        test     = "StringEquals"
        variable = "kms:ViaService"
        values   = ["ssm.${local.region}.amazonaws.com"]
      }
    }
  }

  # Prod: support@ forwarding (the mail bucket and one rule in the shared set).
  dynamic "statement" {
    for_each = each.value.inbound_mail ? [1] : []
    content {
      sid       = "InboundMailBucket"
      actions   = ["s3:*"]
      resources = ["arn:${local.partition}:s3:::camstead-inbound-mail-${local.account}"]
    }
  }
  dynamic "statement" {
    for_each = each.value.inbound_mail ? [1] : []
    content {
      sid = "InboundMailRule"
      actions = [
        "ses:CreateReceiptRule",
        "ses:UpdateReceiptRule",
        "ses:DeleteReceiptRule",
        "ses:DescribeReceiptRule",
        "ses:DescribeReceiptRuleSet",
      ]
      resources = [
        "arn:${local.partition}:ses:${local.region}:${local.account}:receipt-rule-set/${var.inbound_rule_set}",
        "arn:${local.partition}:ses:${local.region}:${local.account}:receipt-rule-set/${var.inbound_rule_set}:receipt-rule/camstead-*",
      ]
    }
  }

  # Prod: the hub's and the desktop app's downloads on mycamstead.com.
  dynamic "statement" {
    for_each = each.value.downloads ? [1] : []
    content {
      sid       = "DownloadsList"
      actions   = ["s3:ListBucket"]
      resources = ["arn:${local.partition}:s3:::${data.terraform_remote_state.site.outputs.bucket}"]
      condition {
        test     = "StringLike"
        variable = "s3:prefix"
        values   = ["downloads/*"]
      }
    }
  }
  dynamic "statement" {
    for_each = each.value.downloads ? [1] : []
    content {
      sid       = "Downloads"
      actions   = ["s3:GetObject", "s3:PutObject"]
      resources = ["arn:${local.partition}:s3:::${data.terraform_remote_state.site.outputs.bucket}/downloads/*"]
    }
  }
  dynamic "statement" {
    for_each = each.value.downloads ? [1] : []
    content {
      sid       = "DownloadsInvalidate"
      actions   = ["cloudfront:CreateInvalidation", "cloudfront:GetInvalidation"]
      resources = ["arn:${local.partition}:cloudfront::${local.account}:distribution/${data.terraform_remote_state.site.outputs.distribution_id}"]
    }
  }
}

resource "aws_iam_role_policy" "deploy" {
  for_each = var.environments
  name     = "deploy"
  role     = aws_iam_role.deploy[each.key].id
  policy   = data.aws_iam_policy_document.deploy[each.key].json
}
