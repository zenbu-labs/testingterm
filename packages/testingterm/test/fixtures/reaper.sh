echo ready
read -r go
times
i=0
while [ $i -lt 20 ]; do
  sh -c 'i=0; while [ $i -lt 5000 ]; do i=$((i+1)); done'
  i=$((i+1))
done
times
echo reaped
read -r go
