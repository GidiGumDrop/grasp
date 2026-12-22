import subprocess


def pack():
    subprocess.run("ls | wc -l", shell=True, check=True)
