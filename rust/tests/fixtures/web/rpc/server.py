from rpc import greeter_pb2_grpc


class Greeter(greeter_pb2_grpc.GreeterServicer):
    def SayHello(self, request, context):
        return None

    def _helper(self):
        return None


def serve(server):
    greeter_pb2_grpc.add_GreeterServicer_to_server(Greeter(), server)
