#!/usr/bin/env bash
# Tries the planned policies (`make github-plan` first) with IAM's policy
# simulator, which changes nothing: what cloud/template.yaml's functions do
# fits their boundary, other projects' things don't, and the deploy roles
# can't make a role without that boundary.
set -euo pipefail
cd "$(dirname "$0")"
plan=$(terraform show -json github.tfplan)
account=$(aws sts get-caller-identity --query Account --output text)
region=${AWS_REGION:-us-east-1}
failed=0

policy() { # <resource type> <env>
  jq -r --arg t "$1" --arg e "$2" '.planned_values.root_module.resources[]
    | select(.type == $t and .index == $e and .name != "trust") | .values.policy' <<<"$plan"
}
try() { # <allowed|denied> <policy> <action> <resource> [context entry]
  local got
  got=$(aws iam simulate-custom-policy --policy-input-list "$2" --action-names "$3" \
    --resource-arns "$4" ${5:+--context-entries "$5"} \
    --query 'EvaluationResults[0].EvalDecision' --output text)
  if { [ "$1" = allowed ] && [ "$got" = allowed ]; } || { [ "$1" = denied ] && [ "$got" != allowed ]; }; then
    echo "ok: $1 $3 ${4/$account/<account>}"
  else
    echo "FAILED: expected $1, got $got: $3 ${4/$account/<account>}"
    failed=1
  fi
}

for env in ${ENVS:-dev prod}; do
  echo "== $env"
  b=$(policy aws_iam_policy "$env")
  table="arn:aws:dynamodb:$region:$account:table"
  ssm="arn:aws:ssm:$region:$account:parameter"
  for a in GetItem Query PutItem UpdateItem DeleteItem BatchWriteItem ConditionCheckItem; do
    try allowed "$b" "dynamodb:$a" "$table/camstead-hubs-$env"
  done
  try allowed "$b" dynamodb:Query "$table/camstead-identity-$env/index/email"
  try allowed "$b" ssm:GetParameter "$ssm/camstead/$env/auth/signing_keys"
  try allowed "$b" ssm:GetParametersByPath "$ssm/camstead/$env/google/iap"
  try allowed "$b" logs:PutLogEvents "arn:aws:logs:$region:$account:log-group:/aws/lambda/camstead-relay-api-$env:log-stream:a"
  try allowed "$b" ses:SendEmail "arn:aws:ses:$region:$account:identity/mycamstead.com"
  try allowed "$b" execute-api:ManageConnections "arn:aws:execute-api:$region:$account:abc123/v1/POST/@connections/x"
  try allowed "$b" lambda:InvokeFunction "arn:aws:lambda:$region:$account:function:camstead-rendezvous-ws-$env"
  try denied "$b" dynamodb:GetItem "$table/another-product-users"
  try denied "$b" ssm:GetParameter "$ssm/another-product/prod/key"
  try denied "$b" ses:SendEmail "arn:aws:ses:$region:$account:identity/example.org"
  try denied "$b" s3:GetObject "arn:aws:s3:::camstead-artifacts-$account-$region/terraform/site.tfstate"
  try denied "$b" iam:CreateUser "arn:aws:iam::$account:user/x"
  try denied "$b" sts:AssumeRole "arn:aws:iam::$account:role/any"
  if [ "$env" = prod ]; then
    try allowed "$b" ssm:GetParameter "$ssm/camstead/prod/anthropic/api_key"
    try denied "$b" ssm:GetParameter "$ssm/another-product/prod/anthropic/api_key"
    try allowed "$b" s3:GetObject "arn:aws:s3:::camstead-inbound-mail-$account/in/1"
    try denied "$b" ssm:GetParameter "$ssm/camstead/dev/auth/signing_keys"
  else
    try denied "$b" ssm:GetParameter "$ssm/another-product/prod/anthropic/api_key"
    try denied "$b" ssm:GetParameter "$ssm/camstead/prod/auth/signing_keys"
    try denied "$b" dynamodb:GetItem "$table/camstead-hubs-prod"
  fi

  # What the deployed functions' roles really have, inside the boundary
  # (SSMParameterReadPolicy's DescribeParameters is never called).
  for r in $(aws iam list-roles --query "Roles[?starts_with(RoleName, 'camstead-cloud-$env-')].RoleName" --output text); do
    for n in $(aws iam list-role-policies --role-name "$r" --query PolicyNames --output text); do
      doc=$(aws iam get-role-policy --role-name "$r" --policy-name "$n" --query PolicyDocument --output json)
      while read -r stmt; do
        mapfile -t actions < <(jq -r '[.Action] | flatten | .[] | select(. != "ssm:DescribeParameters")' <<<"$stmt")
        # A trailing wildcard stands for one name under it.
        mapfile -t resources < <(jq -r '[.Resource] | flatten | .[] | sub("\\*$"; ":1")' <<<"$stmt")
        [ ${#actions[@]} -gt 0 ] || continue
        bad=$(aws iam simulate-custom-policy --policy-input-list "$(jq -c '{Version: "2012-10-17", Statement: [del(.Condition)]}' <<<"$stmt")" \
          --permissions-boundary-policy-input-list "$b" --action-names "${actions[@]}" --resource-arns "${resources[@]}" \
          --query "EvaluationResults[?EvalDecision!='allowed'].[EvalActionName,EvalResourceName]" --output text)
        if [ -n "$bad" ]; then
          echo "FAILED: $r ($n) needs ${bad//$account/<account>}"
          failed=1
        fi
      done < <(jq -c '.Statement[] | select(.Effect == "Allow")' <<<"$doc")
    done
    echo "ok: $r fits"
  done

  d=$(policy aws_iam_role_policy "$env")
  role="arn:aws:iam::$account:role/camstead-cloud-$env-FunctionRole-1"
  bounded="ContextKeyName=iam:PermissionsBoundary,ContextKeyValues=arn:aws:iam::$account:policy/camstead-function-boundary-$env,ContextKeyType=string"
  other="ContextKeyName=iam:PermissionsBoundary,ContextKeyValues=arn:aws:iam::aws:policy/AdministratorAccess,ContextKeyType=string"
  for a in CreateRole PutRolePolicy PutRolePermissionsBoundary; do
    try allowed "$d" "iam:$a" "$role" "$bounded"
    try denied "$d" "iam:$a" "$role" "$other"
    try denied "$d" "iam:$a" "$role"
  done
  try denied "$d" iam:DeleteRolePermissionsBoundary "$role"
  try denied "$d" iam:CreatePolicyVersion "arn:aws:iam::$account:policy/camstead-function-boundary-$env"
done
exit $failed
