# terraform test: the plan encrypts the production bucket with KMS.
run "encrypted_at_rest" {
  command = plan

  assert {
    condition     = one(aws_s3_bucket_server_side_encryption_configuration.data.rule).apply_server_side_encryption_by_default[0].sse_algorithm == "aws:kms"
    error_message = "the production bucket is not encrypted with KMS"
  }
}
