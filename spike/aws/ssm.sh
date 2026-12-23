#!/bin/bash
# SSM driver for the measurement box of the spike (throwaway).
#   ssm.sh push            : sends spike/ (without target) to /root/spike
#   ssm.sh run "<cmd>"     : runs a command (bash -lc), waits, prints the output
# Env: AWS_PROFILE (read by the AWS CLI), AWS_REGION (required), STACK (default nuclear-spike).
set -euo pipefail
I=$(aws cloudformation describe-stack-resource --region "$AWS_REGION" \
  --stack-name "${STACK:-nuclear-spike}" --logical-resource-id Box --query StackResourceDetail.PhysicalResourceId --output text)
run() {
  local params
  params=$(python3 -c 'import json,sys; print(json.dumps({"commands":[sys.argv[1]],"executionTimeout":["3600"]}))' "$1")
  local id
  id=$(aws ssm send-command --region "$AWS_REGION" --instance-ids "$I" \
    --document-name AWS-RunShellScript --parameters "$params" --query Command.CommandId --output text)
  for _ in $(seq 1 120); do
    sleep 5
    st=$(aws ssm get-command-invocation --region "$AWS_REGION" --command-id "$id" --instance-id "$I" --query Status --output text 2>/dev/null || echo Pending)
    case $st in Success|Failed|Cancelled|TimedOut) break;; esac
  done
  aws ssm get-command-invocation --region "$AWS_REGION" --command-id "$id" --instance-id "$I" \
    --query '[Status,StandardOutputContent,StandardErrorContent]' --output text
}
case $1 in
  push)
    b64=$(tar czf - -C "$(dirname "$0")/.." --exclude=target --exclude=aws . | base64 -w0)
    run "mkdir -p /root/spike && echo $b64 | base64 -d | tar xzf - -C /root/spike && ls /root/spike" ;;
  run) run "$2" ;;
esac
