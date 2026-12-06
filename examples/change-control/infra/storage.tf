# The production bucket. Encryption at rest is a configuration value, so CC-02.01 is
# backed by deterministic checks instead of a TLA+ property.
resource "aws_s3_bucket" "data" {
  bucket = "example-production-data"
}

resource "aws_s3_bucket_server_side_encryption_configuration" "data" {
  bucket = aws_s3_bucket.data.id
  rule {
    apply_server_side_encryption_by_default {
      sse_algorithm = "aws:kms"
    }
  }
}
