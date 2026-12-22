import hashlib


def store(password):
    return hashlib.sha1(password).hexdigest()
